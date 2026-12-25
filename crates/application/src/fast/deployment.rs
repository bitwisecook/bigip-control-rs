// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An application that FAST makes from a template, for a deployment by AS3.
//!
//! FAST only renders the template. Its own deployment sends a request again
//! without proof, joins the work of its callers and saves the whole device.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bigip_call::secret::{self, SecretToken};
use serde_json::{Value, json};

use super::{Document as _, FastApplicationDefinition};
use crate::as3::Declaration;
use crate::as3::deployment::{DeploymentError, TenantDocument};
use crate::document::Invalid;
use crate::document::typed::escaped;

/// Where FAST keeps the template and the parameters of an application.
const METADATA: &str = "fast";
const COMMON_ROUTE_DOMAINS: &str = "useCommonRouteDomainTenant";
const NOT_ENCRYPTED: &str = "eyJhbGciOiJkaXIiLCJlbmMiOiJub25lIn0";

/// A template or an application that this library does not deploy.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum RenderError {
    #[error(transparent)]
    Invalid(#[from] Invalid),
    #[error("the name of a template has the form SET/TEMPLATE")]
    Name,
    /// A plan shows its documents, so they cannot have the value of a secret.
    #[error(
        "the parameter {0} has a secret value. Use a token such as {{\"secret\": \"name\", \"version\": \"1\"}}"
    )]
    Value(String),
    #[error("the parameter {0} has an incorrect token")]
    Token(String),
    #[error("the token in the parameter {0} needs a version")]
    Version(String),
    /// FAST reserves an address also for a rendering.
    #[error("the parameter {0} takes an address from an IPAM provider: give an address")]
    Ipam(String),
    /// FAST writes `<` as `&lt;`, so the reply does not show which one it was.
    #[error(
        "{0} has the text &lt; or &gt;, and the reply of FAST does not keep it apart from < or >"
    )]
    Ambiguous(&'static str),
    /// A parameter gives only its own part of the document.
    #[error(
        "the text of the parameter {0} changes the document that the template makes in other places"
    )]
    Structure(String),
    #[error("FAST does not render the template with a check text in place of the parameter {0}")]
    Check(String),
    #[error("the template puts the secret {0} in a place that is not for a secret")]
    Exposed(String),
    #[error("the reply of FAST has no {0} that this library can read")]
    Reply(&'static str),
    #[error("the template sets {0} for the whole tenant")]
    Tenant(String),
    #[error(transparent)]
    Deployment(#[from] DeploymentError),
}

/// A secret parameter, and the text that FAST gets in its place.
#[derive(Clone, PartialEq)]
struct Marked {
    parameter: String,
    marker: String,
    token: Value,
}

/// A request that renders one template. It has no secret.
#[derive(Clone, PartialEq)]
pub struct RenderRequest {
    template: String,
    /// With a marker in place of each token.
    body: Value,
    marked: Vec<Marked>,
    /// The parameters with a text that can end its place in a template.
    checked: Vec<Checked>,
}

/// A text parameter, and the plain text that takes its place in the check.
#[derive(Clone, PartialEq)]
struct Checked {
    parameter: String,
    marker: String,
}

/// The parameters are long, so this shows only the name of the template.
impl std::fmt::Debug for RenderRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RenderRequest")
            .field("template", &self.template)
            .finish_non_exhaustive()
    }
}

impl RenderRequest {
    /// Takes the JSON of a [`FastApplicationDefinition`], with a token in place
    /// of each secret parameter.
    ///
    /// # Errors
    /// The definition is not valid, or has the value of a secret.
    pub fn from_json(mut definition: Value) -> Result<Self, RenderError> {
        let template = definition["name"].as_str().unwrap_or_default().to_owned();
        let is_name = |part: &str| {
            let is_permitted = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
            part.chars().all(is_permitted) && part.chars().any(|c| c != '.')
        };
        let parts: Vec<_> = template.split('/').collect();
        if parts.len() != 2 || !parts.into_iter().all(is_name) {
            return Err(RenderError::Name);
        }
        let mut marked = Vec::new();
        mark(&mut definition["parameters"], "", &mut marked)?;
        FastApplicationDefinition::from_json(&definition)?;
        let mut open = definition["parameters"].clone();
        for one in &marked {
            if let Some(place) = open.pointer_mut(&one.parameter) {
                *place = Value::Null;
            }
        }
        match secret::find(&open) {
            Ok(found) => found
                .value
                .map_or(Ok(()), |path| Err(RenderError::Value(path)))?,
            Err(
                secret::TokenError::Value(path)
                | secret::TokenError::Token(path)
                | secret::TokenError::Field(path),
            ) => return Err(RenderError::Token(path)),
            Err(_) => return Err(RenderError::Token(String::new())),
        }
        if is_ambiguous(&open) {
            return Err(RenderError::Ambiguous("a parameter"));
        }
        if texts(&open).any(|text| marked.iter().any(|one| text.contains(&one.marker))) {
            return Err(RenderError::Ambiguous("a parameter"));
        }
        let mut checked = Vec::new();
        find_checked(&open, "", &mut checked);
        if texts(&open).any(|text| checked.iter().any(|one| text.contains(&one.marker))) {
            return Err(RenderError::Ambiguous("a parameter"));
        }
        Ok(Self {
            template,
            body: definition,
            marked,
            checked,
        })
    }

    /// The name, `SET/TEMPLATE`.
    #[must_use]
    pub fn template(&self) -> &str {
        &self.template
    }

    /// The body for `POST /mgmt/shared/fast/render`.
    #[must_use]
    pub fn body(&self) -> Value {
        json!([self.body])
    }

    /// The body of a second rendering, with a plain text in place of each text
    /// that can change other parts of the document. `None` if there is no such
    /// text. [`Self::read`] compares the two replies.
    #[must_use]
    pub fn check_body(&self) -> Option<Value> {
        let mut body = self.body.clone();
        for one in &self.checked {
            if let Some(place) = body["parameters"].pointer_mut(&one.parameter) {
                *place = one.marker.as_str().into();
            }
        }
        (!self.checked.is_empty()).then(|| json!([body]))
    }

    /// The error for a refusal of [`Self::check_body`].
    #[must_use]
    pub fn check_refused(&self) -> RenderError {
        RenderError::Check(self.checked_names())
    }

    fn checked_names(&self) -> String {
        let names: Vec<_> = self.checked.iter().map(|one| &*one.parameter).collect();
        names.join(", ")
    }

    /// Checks the reply of `GET /mgmt/shared/fast/templates/SET/TEMPLATE`. Do
    /// this first, because a rendering with an IPAM parameter has an effect.
    ///
    /// # Errors
    /// A parameter takes its value from an IPAM provider, or the template has a
    /// text that the reply of a rendering does not keep.
    pub fn check_template(&self, template: &Value) -> Result<(), RenderError> {
        if !template.is_object() {
            return Err(RenderError::Reply("template"));
        }
        if is_ambiguous(template) {
            return Err(RenderError::Ambiguous("the template"));
        }
        let given = self.body["parameters"].as_object().into_iter().flatten();
        let mut given = given.filter(|(_, value)| !matches!(value, Value::Null));
        match given.find(|(name, _)| takes_address(template, name)) {
            Some((name, _)) => Err(RenderError::Ipam(name.clone())),
            None => Ok(()),
        }
    }

    /// Reads the reply of `POST /mgmt/shared/fast/render`, and the reply for
    /// [`Self::check_body`] if there is one.
    ///
    /// # Errors
    /// The reply does not have one application, a text changes the document in
    /// other places, or the template puts a secret in a place that is not for one.
    pub fn read(&self, reply: &Value, check: Option<&Value>) -> Result<Rendered, RenderError> {
        let application = |reply: &Value| match reply["message"].as_array().map(Vec::as_slice) {
            Some([one]) => Ok(one.clone()),
            _ => Err(RenderError::Reply("application")),
        };
        let mut one = application(reply)?;
        if !self.checked.is_empty() {
            let check = application(check.ok_or_else(|| self.check_refused())?)?;
            if !self.has_same_form(&one["appDef"], &check["appDef"]) {
                return Err(RenderError::Structure(self.checked_names()));
            }
        }
        restore_text(&mut one);
        let mut metadata = one["metaData"].take();
        let addresses = metadata["ipamAddrs"].as_object();
        if addresses.is_some_and(|all| !all.is_empty()) {
            return Err(RenderError::Ipam("ipamAddrs".into()));
        }
        let metadata = metadata
            .as_object_mut()
            .filter(|metadata| metadata.get("template") == Some(&self.template.as_str().into()))
            .ok_or(RenderError::Reply("template"))?;
        // The time is not a part of the intent, so a repeat has the same one.
        metadata.remove("lastModified");
        let mut view = self.body["parameters"].clone();
        for one in &self.marked {
            remove(&mut view, &one.parameter);
        }
        metadata.insert("view".into(), view);

        let mut declaration = one["appDef"].take();
        if declaration["class"] == "AS3" {
            declaration = declaration["declaration"].take();
        }
        for one in &self.marked {
            fill(&mut declaration, one);
        }
        remove_empty(&mut declaration);
        for one in &self.marked {
            if texts(&declaration).any(|text| text.contains(&one.marker)) {
                return Err(RenderError::Exposed(one.parameter.clone()));
            }
        }
        let (tenant, application) = names(&declaration)?;
        if let Some(tenant) = declaration[&tenant].as_object_mut() {
            tenant.remove(COMMON_ROUTE_DOMAINS);
        }
        let block = &mut declaration[&tenant][&application];
        if !block["constants"].is_object() {
            block["constants"] = json!({"class": "Constants"});
        }
        block["constants"][METADATA] = Value::Object(std::mem::take(metadata));
        let declaration = Declaration::from_json(declaration).map_err(DeploymentError::from)?;
        let found = TenantDocument::split(&declaration)?;
        let [document] = <[_; 1]>::try_from(found).map_err(|_| RenderError::Reply("tenant"))?;
        Ok(Rendered {
            template: self.template.clone(),
            application,
            document,
        })
    }

    /// Whether two documents differ only in the texts that have a marker.
    fn has_same_form(&self, found: &Value, check: &Value) -> bool {
        match (found, check) {
            (Value::Object(found), Value::Object(check)) => {
                found.len() == check.len()
                    && check.iter().all(|(name, check)| {
                        let found = found.get(name);
                        found.is_some_and(|found| self.has_same_form(found, check))
                    })
            }
            (Value::Array(found), Value::Array(check)) => {
                let mut pairs = found.iter().zip(check);
                found.len() == check.len() && pairs.all(|(one, two)| self.has_same_form(one, two))
            }
            (Value::String(_), Value::String(text))
                if self.checked.iter().any(|one| text.contains(&one.marker)) =>
            {
                true
            }
            _ => found == check,
        }
    }
}

/// One application that FAST rendered, with a token in place of each secret.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    template: String,
    application: String,
    document: TenantDocument,
}

impl Rendered {
    #[must_use]
    pub fn template(&self) -> &str {
        &self.template
    }

    #[must_use]
    pub fn tenant(&self) -> &str {
        self.document.tenant()
    }

    #[must_use]
    pub fn application(&self) -> &str {
        &self.application
    }

    /// The declaration of AS3 with only this application. The tenant can have
    /// others on the device, so do not send it alone.
    #[must_use]
    pub const fn declaration(&self) -> &Value {
        self.document.declaration()
    }
}

/// Puts a marker in place of each token.
fn mark(value: &mut Value, path: &str, found: &mut Vec<Marked>) -> Result<(), RenderError> {
    match value {
        Value::Object(block) if block.contains_key("secret") => {
            // The error of `serde` can have the value, so it is not used.
            let token: SecretToken = serde_json::from_value(value.clone())
                .map_err(|_| RenderError::Token(path.to_owned()))?;
            if token.version().is_none() {
                return Err(RenderError::Version(path.to_owned()));
            }
            // Base64 without `=`, because a template can check the form.
            let marker = STANDARD.encode(format!("bigip-control secret {:06}", found.len()));
            found.push(Marked {
                parameter: path.to_owned(),
                token: std::mem::replace(value, marker.as_str().into()),
                marker,
            });
            Ok(())
        }
        Value::Object(block) => block
            .iter_mut()
            .try_for_each(|(name, value)| mark(value, &format!("{path}/{}", escaped(name)), found)),
        Value::Array(items) => items
            .iter_mut()
            .enumerate()
            .try_for_each(|(at, value)| mark(value, &format!("{path}/{at}"), found)),
        _ => Ok(()),
    }
}

/// Finds each text that can end its place in a template of JSON or YAML.
fn find_checked(value: &Value, path: &str, found: &mut Vec<Checked>) {
    match value {
        Value::String(text) if !is_plain(text) => found.push(Checked {
            parameter: path.to_owned(),
            // Base64 without `=`, as for a secret.
            marker: STANDARD.encode(format!("bigip-control values {:06}", found.len())),
        }),
        Value::Object(block) => block.iter().for_each(|(name, value)| {
            find_checked(value, &format!("{path}/{}", escaped(name)), found);
        }),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .for_each(|(at, value)| find_checked(value, &format!("{path}/{at}"), found)),
        _ => {}
    }
}

fn is_plain(text: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || " _-./:%=+()@".contains(c);
    text.chars().all(is_plain) && !text.contains(": ") && text.trim() == text
}

/// Puts a token back where AS3 has the marker as the text of a secret.
fn fill(value: &mut Value, marked: &Marked) {
    match value {
        Value::Object(block)
            if block.get("ciphertext") == Some(&marked.marker.as_str().into())
                && block.get("protected").is_none_or(|it| it == NOT_ENCRYPTED) =>
        {
            block.remove("ciphertext");
            block.remove("protected");
            let token = marked.token.as_object().cloned().unwrap_or_default();
            block.extend(token);
        }
        Value::Object(block) => block.values_mut().for_each(|value| fill(value, marked)),
        Value::Array(items) => items.iter_mut().for_each(|value| fill(value, marked)),
        _ => {}
    }
}

/// A template writes an optional password that nobody gave as an empty secret.
fn remove_empty(value: &mut Value) {
    match value {
        Value::Object(block) => {
            block.retain(|_, value| value.get("ciphertext") != Some(&"".into()));
            block.values_mut().for_each(remove_empty);
        }
        Value::Array(items) => items.iter_mut().for_each(remove_empty),
        _ => {}
    }
}

fn remove(value: &mut Value, pointer: &str) {
    let Some((owner, name)) = pointer.rsplit_once('/') else {
        return;
    };
    match value.pointer_mut(owner) {
        Some(Value::Object(block)) => {
            block.remove(&name.replace("~1", "/").replace("~0", "~"));
        }
        // The other entries keep their places.
        Some(Value::Array(items)) => {
            if let Some(item) = name.parse().ok().and_then(|at: usize| items.get_mut(at)) {
                *item = Value::Null;
            }
        }
        _ => {}
    }
}

/// The names of the one tenant and its one application.
fn names(declaration: &Value) -> Result<(String, String), RenderError> {
    let of_class = |block: &Value, class: &str| {
        let all = block.as_object().into_iter().flatten();
        let mut all = all.filter(|(_, value)| value["class"] == class);
        match (all.next(), all.next()) {
            (Some((name, _)), None) => Some(name.clone()),
            _ => None,
        }
    };
    let tenant = of_class(declaration, "Tenant").ok_or(RenderError::Reply("tenant"))?;
    let block = &declaration[&tenant];
    let application = of_class(block, "Application").ok_or(RenderError::Reply("application"))?;
    // FAST itself leaves this setting out, and `true` is the default of AS3.
    let is_default = |name: &str, value: &Value| name == COMMON_ROUTE_DOMAINS && *value == true;
    let mut others = block.as_object().into_iter().flatten();
    let other = others.find(|(name, value)| {
        **name != application && *name != "class" && !is_default(name, value)
    });
    match other {
        Some((other, _)) => Err(RenderError::Tenant(other.clone())),
        None => Ok((tenant, application)),
    }
}

/// Whether the schema of a template, or of one in it, has this parameter with a
/// value from an IPAM provider.
fn takes_address(template: &Value, parameter: &str) -> bool {
    match template {
        Value::Object(block) => {
            let own = block.get("properties").and_then(|all| all.get(parameter));
            own.is_some_and(has_provider)
                || block.values().any(|value| takes_address(value, parameter))
        }
        Value::Array(items) => items.iter().any(|value| takes_address(value, parameter)),
        _ => false,
    }
}

fn has_provider(schema: &Value) -> bool {
    match schema {
        Value::Object(block) => {
            block.contains_key("ipFromIpam") || block.values().any(has_provider)
        }
        Value::Array(items) => items.iter().any(has_provider),
        _ => false,
    }
}

/// Each text and each name in a document.
fn texts(value: &Value) -> Box<dyn Iterator<Item = &str> + '_> {
    match value {
        Value::String(text) => Box::new(std::iter::once(text.as_str())),
        Value::Array(items) => Box::new(items.iter().flat_map(texts)),
        Value::Object(block) => Box::new(
            block
                .iter()
                .flat_map(|(name, value)| std::iter::once(name.as_str()).chain(texts(value))),
        ),
        _ => Box::new(std::iter::empty()),
    }
}

fn is_ambiguous(value: &Value) -> bool {
    texts(value).any(|text| text.contains("&lt;") || text.contains("&gt;"))
}

/// FAST changes `<` and `>` in each reply, and not in what it deploys.
fn restore_text(value: &mut Value) {
    let plain = |text: &str| text.replace("&lt;", "<").replace("&gt;", ">");
    match value {
        Value::String(text) => *text = plain(text),
        Value::Array(items) => items.iter_mut().for_each(restore_text),
        Value::Object(block) => {
            let old = std::mem::take(block).into_iter();
            block.extend(old.map(|(name, mut value)| {
                restore_text(&mut value);
                (plain(&name), value)
            }));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;

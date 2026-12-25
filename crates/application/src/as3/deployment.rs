// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The requests that deploy one tenant of a declaration, and their replies.
//!
//! AS3 owns the whole partition of a tenant, so each tenant is a step of its
//! own. The library writes the request around the tenant: always the update
//! mode `selective`, and never a save of the whole device.
//!
//! A reply can hold secrets. These types keep the kinds, the paths and the
//! names of properties, and drop each value and each text of the device.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Value, json};

use super::{Declaration, Invalid, check};
use crate::document::typed::escaped;

mod secrets;

pub use bigip_planner::as3::{Effect, ObjectChange, StoredApplication};
pub use secrets::{Form, Protected, fill};

/// The tenant that all other tenants share.
const COMMON: &str = "Common";
/// The key that AS3 compares with its stored declaration.
const LOCK_KEY: &str = "optimisticLockKey";

/// A declaration that this library does not deploy.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum DeploymentError {
    #[error(transparent)]
    Invalid(#[from] Invalid),
    #[error("the declaration has no tenant")]
    NoTenant,
    #[error("the tenant Common belongs to the whole device, and this library does not deploy it")]
    Common,
    /// A plan shows its documents, so they cannot have the value of a secret.
    /// The path can name a place, and never has the value.
    #[error(
        "{0} has a secret value. Use a token such as {{\"secret\": \"name\", \"version\": \"1\"}}"
    )]
    Value(String),
    #[error("{0} has an incorrect token, or it is not a place for a secret")]
    Token(String),
    /// AS3 never says which secret it has.
    #[error("the token in {0} needs a version")]
    Version(String),
    /// The request decides this, and not the document.
    #[error("{path} is not permitted here: {reason}")]
    Setting { path: String, reason: &'static str },
}

/// One tenant of a declaration, which becomes one step of a plan.
#[derive(Clone, PartialEq)]
pub struct TenantDocument {
    tenant: String,
    /// The declaration with only this tenant.
    declaration: Value,
    protected: Vec<Protected>,
}

/// A declaration is long, so this shows only the name of its tenant.
impl std::fmt::Debug for TenantDocument {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TenantDocument")
            .field("tenant", &self.tenant)
            .finish_non_exhaustive()
    }
}

impl TenantDocument {
    /// The tenants of a declaration, in the order of their names.
    ///
    /// # Errors
    /// The declaration has no tenant, has the tenant `Common`, or has a setting
    /// that the request decides, such as `syncToGroup`.
    pub fn split(declaration: &Declaration) -> Result<Vec<Self>, DeploymentError> {
        check(&declaration.document)?;
        check_request(&declaration.document)?;
        let adc = declaration.adc();
        check_settings(adc)?;
        let mut names: Vec<_> = declaration.tenants().collect();
        names.sort_unstable();
        if names.is_empty() {
            return Err(DeploymentError::NoTenant);
        }
        if adc.get(COMMON).is_some() {
            return Err(DeploymentError::Common);
        }
        secrets::check(adc)?;
        let alone = |name: &&str| {
            let mut one = adc.clone();
            let kept = |key: &String, value: &Value| key == name || value["class"] != "Tenant";
            super::map(&mut one).retain(|key, value| kept(key, value));
            Ok(Self {
                tenant: (*name).to_owned(),
                protected: secrets::check(&one)?,
                declaration: one,
            })
        };
        names.iter().map(alone).collect()
    }

    /// The name of the tenant, which is also its partition.
    #[must_use]
    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    /// The `id` of the document. A deployment replaces it with the ID of the
    /// attempt, so a preview shows it.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.declaration["id"].as_str()
    }

    /// Each secret of the document, as a token.
    #[must_use]
    pub fn protected(&self) -> &[Protected] {
        &self.protected
    }

    /// The declaration with only this tenant, and tokens in place of secrets.
    #[must_use]
    pub const fn declaration(&self) -> &Value {
        &self.declaration
    }

    /// The request that gives the difference and changes no object of the
    /// tenant. AS3 still makes and removes objects of its own.
    #[must_use]
    pub fn dry_run(&self) -> Value {
        traced(self.selective(), &self.tenant)
    }

    /// The request that deploys the tenant.
    ///
    /// `attempt` is the ID that finds the task after a lost reply. `lock_key` is
    /// the key of the stored declaration that the plan read. AS3 refuses the
    /// request if the key is an old one. Without a stored declaration there is
    /// no key.
    ///
    /// The request has the tokens. [`fill`] puts the secrets in the copy that
    /// the driver sends.
    #[must_use]
    pub fn deploy(&self, attempt: &str, lock_key: Option<&str>) -> Value {
        addressed(self.selective(), &self.tenant, attempt, lock_key)
    }

    fn selective(&self) -> Value {
        selective(&self.declaration)
    }
}

fn selective(declaration: &Value) -> Value {
    let mut declaration = declaration.clone();
    declaration["updateMode"] = "selective".into();
    declaration
}

fn traced(mut declaration: Value, tenant: &str) -> Value {
    let controls = super::entry(&mut declaration[tenant], "controls", "Controls");
    controls["traceResponse"] = true.into();
    request("dry-run", &declaration)
}

fn addressed(mut declaration: Value, tenant: &str, attempt: &str, lock_key: Option<&str>) -> Value {
    declaration["id"] = attempt.into();
    if let Some(key) = lock_key {
        declaration[tenant][LOCK_KEY] = key.into();
    }
    request("deploy", &declaration)
}

/// The request that removes a tenant, with each object in its partition.
///
/// It deploys the tenant without an application. Never send `action: remove`
/// for one tenant: AS3 does not read the tenant from the path of a `POST`, and
/// removes every tenant. A `DELETE` saves the configuration of the device.
#[must_use]
pub fn removal(tenant: &str, attempt: &str, lock_key: Option<&str>) -> Value {
    let declaration = json!({
        "class": "ADC",
        "schemaVersion": "3.0.0",
        tenant: {"class": "Tenant"},
    });
    addressed(selective(&declaration), tenant, attempt, lock_key)
}

fn request(action: &str, declaration: &Value) -> Value {
    json!({
        "class": "AS3",
        "action": action,
        "persist": false,
        "declaration": declaration,
    })
}

fn refused(path: &str, reason: &'static str) -> DeploymentError {
    DeploymentError::Setting {
        path: path.into(),
        reason,
    }
}

/// The properties around a declaration can send it to another device, save the
/// device or synchronise a group, so only those without an effect stay.
fn check_request(document: &Value) -> Result<(), DeploymentError> {
    if document["class"] != "AS3" {
        return Ok(());
    }
    for (name, value) in document.as_object().into_iter().flatten() {
        let reason = match name.as_str() {
            "$schema" | "class" | "declaration" => continue,
            "action" if value == "deploy" => continue,
            "persist" if value == false => continue,
            "syncToGroup" if value == "" => continue,
            "targetHost" if value == "localhost" => continue,
            "action" => "the program selects a preview, a deployment or a removal",
            "persist" => "a save of the configuration is a step of its own",
            "syncToGroup" => "a synchronisation of the group is a step of its own",
            _ => "the library writes the request around the declaration",
        };
        return Err(refused(&format!("/{name}"), reason));
    }
    Ok(())
}

fn check_settings(adc: &Value) -> Result<(), DeploymentError> {
    if adc["updateMode"] == "complete" {
        return Err(refused(
            "/updateMode",
            "complete removes each tenant that the declaration leaves out",
        ));
    }
    if adc.get("target").is_some() {
        return Err(refused("/target", "the program selects the device"));
    }
    for (name, block) in adc.as_object().into_iter().flatten() {
        let (at, controls) = match name.as_str() {
            "controls" => (String::new(), Some(block)),
            _ if block["class"] == "Tenant" => {
                if block.get(LOCK_KEY).is_some() {
                    return Err(refused(
                        &format!("/{}/{LOCK_KEY}", escaped(name)),
                        "the library reads the key of the stored declaration",
                    ));
                }
                (format!("/{}", escaped(name)), block.get("controls"))
            }
            _ => continue,
        };
        for control in ["dryRun", "trace", "traceResponse"] {
            if controls.is_some_and(|controls| controls[control] == true) {
                return Err(refused(
                    &format!("{at}/controls/{control}"),
                    "the preview of the library decides what AS3 traces",
                ));
            }
        }
    }
    Ok(())
}

/// The version of AS3 on a device, from `GET /mgmt/shared/appsvcs/info`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Info {
    pub version: String,
    pub release: String,
    /// The newest version of the schema that a declaration can name.
    pub schema_current: String,
    /// The oldest one.
    pub schema_minimum: String,
}

/// A reply that does not have the form of AS3. The text names a place, and has
/// no part of the reply.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("the reply of AS3 has no {0} that this library can read")]
pub struct UnknownReply(pub &'static str);

fn text(value: &Value, what: &'static str) -> Result<String, UnknownReply> {
    match value {
        Value::String(text) if !text.is_empty() => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        _ => Err(UnknownReply(what)),
    }
}

impl Info {
    /// # Errors
    /// The reply does not have the versions.
    pub fn from_reply(reply: &Value) -> Result<Self, UnknownReply> {
        Ok(Self {
            version: text(&reply["version"], "version")?,
            release: text(&reply["release"], "release")?,
            schema_current: text(&reply["schemaCurrent"], "current schema version")?,
            schema_minimum: text(&reply["schemaMinimum"], "minimum schema version")?,
        })
    }
}

/// The declaration of one tenant that the device keeps, from
/// `GET /mgmt/shared/appsvcs/declare/TENANT?showHash=true`.
///
/// Each secret in it is encrypted text of that device.
#[derive(Clone, PartialEq)]
pub struct StoredTenant {
    tenant: String,
    declaration: Value,
    lock_key: String,
}

impl std::fmt::Debug for StoredTenant {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredTenant")
            .field("tenant", &self.tenant)
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}

impl StoredTenant {
    /// # Errors
    /// The reply has no declaration with this tenant and its lock key.
    pub fn from_reply(tenant: &str, mut reply: Value) -> Result<Self, UnknownReply> {
        if reply["class"] != "ADC" || reply[tenant]["class"] != "Tenant" {
            return Err(UnknownReply("tenant"));
        }
        let block = super::map(&mut reply[tenant]);
        let lock_key = block.remove(LOCK_KEY).unwrap_or_default();
        Ok(Self {
            tenant: tenant.into(),
            lock_key: text(&lock_key, "lock key")?,
            declaration: reply,
        })
    }

    #[must_use]
    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    /// The ID of the last request that AS3 accepted for the tenant. AS3 writes
    /// it for a request that failed too, and does not write it when a restart
    /// stopped the request. So it does not prove what the device has.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.declaration["id"].as_str()
    }

    /// The key that [`TenantDocument::deploy`] takes. It is the key of the stored
    /// declaration, and the device can have other objects.
    #[must_use]
    pub fn lock_key(&self) -> &str {
        &self.lock_key
    }

    /// The declaration without the key. It has encrypted secrets.
    #[must_use]
    pub const fn declaration(&self) -> &Value {
        &self.declaration
    }

    /// The request that deploys this declaration again on the same device. AS3
    /// takes its own encrypted secrets back. `lock_key` is the key of the
    /// declaration that the device has now.
    #[must_use]
    pub fn restore(&self, attempt: &str, lock_key: Option<&str>) -> Value {
        addressed(
            selective(&self.declaration),
            &self.tenant,
            attempt,
            lock_key,
        )
    }

    /// The request that shows how the device differs from this declaration.
    #[must_use]
    pub fn dry_run(&self) -> Value {
        traced(selective(&self.declaration), &self.tenant)
    }

    /// The declaration with one application put in or taken out. Each other one
    /// stays as AS3 gave it, with its encrypted secrets.
    #[must_use]
    pub fn with_application(&self, name: &str, block: Option<&Value>) -> Self {
        let mut changed = self.clone();
        let tenant = super::map(&mut changed.declaration[&self.tenant]);
        match block {
            Some(block) => _ = tenant.insert(name.to_owned(), block.clone()),
            None => _ = tenant.remove(name),
        }
        changed
    }

    /// The applications of the tenant, by name.
    #[must_use]
    pub fn applications(&self) -> BTreeMap<String, StoredApplication> {
        bigip_planner::as3::applications(&self.tenant, &self.declaration, |one| {
            secrets::check(one).is_err()
        })
    }

    /// Whether the declaration has a secret, also in encrypted form.
    #[must_use]
    pub fn has_secret(&self) -> bool {
        secrets::check(&self.declaration).is_err()
    }

    /// A stored declaration that [`Self::declaration`] gave earlier. The key is
    /// of that time.
    ///
    /// # Errors
    /// The document is not the declaration of this tenant.
    pub fn from_declaration(tenant: &str, declaration: Value) -> Result<Self, UnknownReply> {
        if declaration["class"] != "ADC" || declaration[tenant]["class"] != "Tenant" {
            return Err(UnknownReply("tenant"));
        }
        Ok(Self {
            tenant: tenant.into(),
            lock_key: String::new(),
            declaration,
        })
    }
}

/// The state of a task.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Running,
    /// A restart of AS3 ended the task. What it did before is not known.
    Cancelled,
    Finished,
}

/// What AS3 did with a tenant.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    NoChange,
    Success,
    Failed(Failure),
}

/// Why AS3 did not deploy a tenant. The text of the device can have a secret,
/// so it is not here.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// Another request runs. This one changed nothing.
    Busy,
    /// The stored declaration has another lock key. Nothing changed.
    Changed,
    /// The declaration does not follow the types of AS3. Nothing changed.
    Invalid,
    /// This version of BIG-IP refuses a call that AS3 makes before a change.
    Unsupported,
    /// BIG-IP refused the configuration. Files can stay on the device.
    Refused,
    /// Another error, and nothing says what AS3 did before it.
    Unknown,
}

/// The result of one tenant.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TenantResult {
    /// None for an error before AS3 came to the tenant.
    pub tenant: Option<String>,
    /// 0 if AS3 gave a word and no number.
    pub code: u16,
    pub outcome: Outcome,
    /// The number of a BIG-IP message, such as `0107176c`.
    pub message_id: Option<String>,
}

/// One record of `/mgmt/shared/appsvcs/task`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Task {
    pub id: String,
    pub state: TaskState,
    /// A finished task that only compared the declaration with the device.
    pub dry_run: bool,
    /// The ID of the attempt. A task that runs does not show it.
    pub attempt: Option<String>,
    /// Empty until the task is finished.
    pub results: Vec<TenantResult>,
    /// What the task changes, if the request asked for a trace.
    pub changes: Option<Vec<ObjectChange>>,
}

/// The answer to a request that was not asynchronous.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Answer {
    pub results: Vec<TenantResult>,
    /// What a dry run would change.
    pub changes: Option<Vec<ObjectChange>>,
}

impl Answer {
    /// # Errors
    /// The reply is not an answer of AS3.
    pub fn from_reply(reply: &Value) -> Result<Self, UnknownReply> {
        // An error before AS3 came to the tenant has no list.
        let alone = std::slice::from_ref(reply);
        let results = reply["results"].as_array().map_or(alone, Vec::as_slice);
        Ok(Self {
            results: results.iter().map(result).collect::<Result<_, _>>()?,
            changes: changes(&reply["traces"])?,
        })
    }

    /// The failure of the request, if it has one.
    #[must_use]
    pub fn failure(&self) -> Option<&TenantResult> {
        let failed = |one: &&TenantResult| matches!(one.outcome, Outcome::Failed(_));
        self.results.iter().find(failed)
    }
}

/// The ID of the task in the reply to an asynchronous request.
///
/// # Errors
/// The reply has no ID.
pub fn accepted(reply: &Value) -> Result<String, UnknownReply> {
    text(&reply["id"], "task ID")
}

impl Task {
    /// # Errors
    /// The reply is not the record of a task.
    pub fn from_reply(reply: &Value) -> Result<Self, UnknownReply> {
        let id = accepted(reply)?;
        let results = reply["results"].as_array().filter(|list| !list.is_empty());
        let results = results.ok_or(UnknownReply("result"))?;
        let ids = results.iter().map(|result| &result["declarationId"]);
        let attempt = ids
            .chain([&reply["declaration"]["id"]])
            .filter_map(Value::as_str)
            .find(|id| !id.is_empty());
        let state = match results[0]["message"].as_str() {
            Some("in progress") if results[0]["code"] == 0 => TaskState::Running,
            Some("task cancelled") => TaskState::Cancelled,
            _ => TaskState::Finished,
        };
        let dry_run = results.iter().any(|result| result["dryRun"] == true);
        let results = match state {
            TaskState::Finished => results.iter().map(result).collect::<Result<_, _>>()?,
            _ => vec![],
        };
        Ok(Self {
            id,
            state,
            dry_run,
            attempt: attempt.map(str::to_owned),
            results,
            changes: changes(&reply["traces"])?,
        })
    }

    /// The tasks of a device, the newest first.
    ///
    /// # Errors
    /// The reply is not a list of tasks.
    pub fn list_from_reply(reply: &Value) -> Result<Vec<Self>, UnknownReply> {
        let items = reply["items"].as_array().ok_or(UnknownReply("task list"))?;
        items.iter().map(Self::from_reply).collect()
    }

    /// What the task did with a tenant, or what a dry run would do. None while it
    /// runs, after a cancel, and if the task has no result for the tenant. A
    /// request of this library has one tenant, so a result without a name is for
    /// that one.
    #[must_use]
    pub fn outcome(&self, tenant: &str) -> Option<Outcome> {
        let own = self.results.iter().filter(|result| {
            let named = result.tenant.as_deref();
            named.is_none_or(|name| name == tenant)
        });
        // AS3 can give more than one result for a tenant. A failure decides.
        own.map(|result| result.outcome).max()
    }
}

fn result(result: &Value) -> Result<TenantResult, UnknownReply> {
    // A failed call of AS3 can give a word, such as `ECONNRESET`.
    let is_word = result["code"].is_string();
    let code = result["code"].as_u64().and_then(|c| u16::try_from(c).ok());
    let code = code.or(is_word.then_some(0));
    let code = code.ok_or(UnknownReply("result code"))?;
    let message_id = result["response"].as_str().and_then(message_id);
    let has_reason = message_id.is_some() || is_refused_script(&result["response"]);
    let outcome = match (code, result["message"].as_str()) {
        (200, Some("success")) => Outcome::Success,
        (200, Some("no change")) => Outcome::NoChange,
        _ if is_word => Outcome::Failed(Failure::Unknown),
        (400.., message) => Outcome::Failed(failure(code, message.unwrap_or_default(), has_reason)),
        _ => return Err(UnknownReply("result message")),
    };
    // An error before the first change gives the tenants as a list.
    let tenant = match &result["tenant"] {
        Value::Array(names) if names.len() == 1 => &names[0],
        name => name,
    };
    let tenant = tenant.as_str().filter(|name| !name.is_empty());
    Ok(TenantResult {
        tenant: tenant.map(str::to_owned),
        code,
        outcome,
        message_id,
    })
}

/// The texts of AS3 3.56.0 on 21.1.0.4. AS3 also passes on the status of a call
/// of its own, which can fail in the middle, so a status alone proves nothing.
fn failure(code: u16, message: &str, has_reason: bool) -> Failure {
    match code {
        503 if message.contains("Configuration operation in progress") => Failure::Busy,
        422 if message.starts_with("The hash you submitted does not match") => Failure::Changed,
        422 if message == "declaration is invalid" => Failure::Invalid,
        // The number is of BIG-IP, which refused the whole transaction.
        400 | 422 if message == "declaration failed" && has_reason => Failure::Refused,
        500 if message.contains("Direct access to /mgmt/tm/util/ is not permitted") => {
            Failure::Unsupported
        }
        _ => Failure::Unknown,
    }
}

/// Whether BIG-IP did not take the script of AS3, such as for a syntax error in
/// an iRule. AS3 runs the script after this step, so nothing changed.
fn is_refused_script(response: &Value) -> bool {
    let response = response.as_str().unwrap_or_default();
    let Some((step, body)) = response.split_once(" response=400 body=") else {
        return false;
    };
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    step.ends_with("/mgmt/tm/sys/config merge cli script")
        && body["code"] == 400
        && body["message"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
}

/// The number at the start of a text such as `0107176c:3: Invalid address`.
fn message_id(text: &str) -> Option<String> {
    let (id, _) = text.split_once(':')?;
    let is_id = id.len() == 8 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_id.then(|| id.to_owned())
}

/// The objects in the traces of a reply, in the order of their paths.
fn changes(traces: &Value) -> Result<Option<Vec<ObjectChange>>, UnknownReply> {
    const UNKNOWN: UnknownReply = UnknownReply("difference");
    let Some(traces) = traces.as_object() else {
        return Ok(None);
    };
    let mut found: BTreeMap<(String, String), ObjectChange> = BTreeMap::new();
    let mut has_difference = false;
    for (name, entries) in traces {
        if !name.ends_with("Diff") {
            continue;
        }
        has_difference = true;
        for entry in entries.as_array().ok_or(UNKNOWN)? {
            let steps = entry["path"].as_array().ok_or(UNKNOWN)?;
            let path = steps.first().and_then(Value::as_str).ok_or(UNKNOWN)?;
            let effect = match (entry["kind"].as_str(), steps.len()) {
                (Some("N"), 1) => Effect::Create,
                (Some("D"), 1) => Effect::Delete,
                (Some("N" | "D" | "E" | "A"), _) => Effect::Change,
                _ => return Err(UNKNOWN),
            };
            let path = format!("/{}", path.trim_matches('/'));
            let kind = text(&entry["command"], "kind of an object")?;
            // The steps after the name can be values, such as a key of a record.
            let property = steps.get(2).and_then(Value::as_str);
            found
                .entry((path.clone(), kind.clone()))
                .and_modify(|change| {
                    if change.effect != effect {
                        change.effect = Effect::Change;
                    }
                })
                .or_insert_with(|| ObjectChange {
                    effect,
                    kind,
                    path,
                    properties: BTreeSet::new(),
                })
                .properties
                .extend(property.map(str::to_owned));
        }
    }
    Ok(has_difference.then(|| found.into_values().collect()))
}

#[cfg(test)]
mod tests;

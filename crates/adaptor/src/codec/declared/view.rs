// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The objects of a document of the Declarative API, as a view with types and links.

use std::collections::{BTreeMap, BTreeSet};

use bigip_application::declared::{ApplicationPath, is_object_name};
use bigip_call::secret::{self, TokenError};
use bigip_call::{Class, Problem};
use bigip_object::name::{candidates_in_code, split_port, with_port};
use bigip_object::{Form, Input, Kind, ObjectRef, View};
use serde_json::{Map, Value as Json, json};

use crate::codec::{in_no_folder, rest, ssl, text_entries};
use crate::{Batch, Joined, Native, Reach, Read, in_kinds};

/// The source of the observations in a [`DeclaredView`].
pub const SOURCE: &str = "declaration";

/// The view of a document of the Declarative API.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DeclaredView {
    pub view: View,
    /// The object of each resource, in the order of the document. The
    /// properties of the first one are at `/resources/0/properties`. A resource
    /// that is no object has the reason.
    pub objects: Vec<Result<ObjectRef, Problem>>,
}

/// Makes the view of a document of the Declarative API, without a device. Each
/// resource has the types and the links of its native kind.
///
/// An object has the full name that the device gives it, in the folder of the
/// application. A short name in a link leads to an object of the document.
/// Only the device can tell which object another short name finds, so its field
/// is opaque and has the text of the document, and its link is not loaded. A
/// field that the document does not give is unread, because the device has a
/// default for it. The value of a secret is opaque and has no text.
///
/// ```
/// use bigip_adaptor::codec::declared::document_view;
///
/// // The virtual server names the pool without its folder.
/// let document = serde_json::json!({
///     "name": "shop", "partition": "Common", "resources": [
///         {"kind": "tm:ltm:virtual", "properties": {"name": "https", "pool": "web"}},
///         {"kind": "tm:ltm:pool", "properties": {"name": "web"}},
///     ],
/// });
/// let shop = document_view("east-a", &document)?;
///
/// // The first resource is the virtual server. Follow its link to the pool.
/// let server = shop.objects[0].clone()?;
/// let pool = shop.view.get(&server).unwrap().link("default-pool").unwrap();
/// assert_eq!(pool.name().as_deref(), Some("/Common/shop/web"));
/// # Ok::<_, bigip_call::Problem>(())
/// ```
///
/// The document does not have to be one that the device accepts. The check
/// before a deployment is that of [`Declaration`].
///
/// [`Declaration`]: bigip_application::declared::Declaration
///
/// # Errors
/// `invalid` for JSON that does not name an application and its resources.
pub fn document_view(authority: &str, document: &Json) -> Result<DeclaredView, Problem> {
    let resources = document["resources"]
        .as_array()
        .ok_or_else(|| invalid("the document has no list of resources"))?;
    let folder = folder(document)?;
    let mut seen = BTreeSet::new();
    let mut objects: Vec<_> = resources
        .iter()
        .map(|resource| {
            let key = key(&folder, resource)?;
            if seen.insert(key.clone()) {
                return Ok(key);
            }
            Err(invalid("the document has this object twice").target(key.to_string()))
        })
        .collect();
    let names = Names {
        folder: &folder,
        objects: objects.iter().flatten().cloned().collect(),
    };
    let mut inputs = Vec::new();
    for (object, resource) in objects.iter_mut().zip(resources) {
        let Ok(key) = object else { continue };
        match names.native(key, &resource["properties"]) {
            Ok(native) => inputs.push(native),
            Err(problem) => *object = Err(problem.target(key.to_string())),
        }
    }
    let batch = Batch {
        inputs,
        absent: vec![],
        epochs: BTreeMap::new(),
        source: SOURCE.into(),
        complete: false,
        supplied: false,
        reach: Reach::Kinds,
        activations: BTreeMap::new(),
        joined: Joined::default(),
    };
    let view = crate::assemble(authority, batch, &Read::default())?;
    Ok(DeclaredView { view, objects })
}

fn invalid(message: &str) -> Problem {
    Problem::new(Class::Invalid, "bigip.declared.document", message)
}

/// The folder of the application. A request has its name, and a reply can have
/// its full path.
fn folder(document: &Json) -> Result<String, Problem> {
    let text = |field: &str| document[field].as_str().unwrap_or_default();
    let (partition, name) = (text("partition"), text("name"));
    let name = name.strip_prefix(&format!("/{partition}/")).unwrap_or(name);
    ApplicationPath::new(partition, name)
        .map(|application| application.to_string())
        .map_err(|_| invalid("the document has no valid name and partition of an application"))
}

/// The object of a resource.
fn key(folder: &str, resource: &Json) -> Result<ObjectRef, Problem> {
    let kind = resource["kind"].as_str().unwrap_or_default();
    let known = kind
        .strip_prefix("tm:")
        .map(|kind| Kind::new(&kind.replace(':', "/")))
        .filter(|kind| crate::schema().get(kind).is_some());
    let kind = known.ok_or_else(|| {
        Problem::new(
            Class::Unsupported,
            "bigip.declared.kind",
            "the catalogue does not have the kind of this resource",
        )
    })?;
    let name = resource["properties"]["name"].as_str();
    let name = name
        .filter(|name| is_object_name(name))
        .ok_or_else(|| invalid("the resource has no valid name").target(kind.to_string()))?;
    let name = if in_no_folder(std::slice::from_ref(&kind)) {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    };
    Ok(ObjectRef::new(kind, &name))
}

/// The properties, where each value of a secret is an empty object. The reader
/// keeps that as an opaque value.
fn without_secrets(properties: &Json) -> Json {
    let mut properties = properties.clone();
    let mut hidden = Vec::new();
    while let Err(TokenError::Value(path) | TokenError::Token(path) | TokenError::Field(path)) =
        secret::tokens(&properties)
    {
        let Some(value) = properties.pointer_mut(&path) else {
            return json!({});
        };
        *value = Json::Null;
        hidden.push(path);
    }
    for path in hidden {
        if let Some(value) = properties.pointer_mut(&path) {
            *value = json!({});
        }
    }
    properties
}

/// The names of the objects in a document.
struct Names<'d> {
    folder: &'d str,
    objects: BTreeSet<ObjectRef>,
}

impl Names<'_> {
    fn native(&self, key: &ObjectRef, properties: &Json) -> Result<Native, Problem> {
        let properties = without_secrets(properties);
        let properties = properties
            .as_object()
            .ok_or_else(|| invalid("the properties of the resource are not an object"))?;
        let mut reply = self.reply(&key.kind, properties);
        reply["fullPath"] = json!(key.name);
        let mut native = rest::native(&key.kind, &reply)?;
        native.revision = None;
        leave_unread(&mut native.input, &reply);
        Ok(native)
    }

    /// The properties of a block in the form of a REST reply: a list of parts is
    /// a subcollection, and the name of a declared object is full.
    fn reply(&self, kind: &Kind, properties: &Map<String, Json>) -> Json {
        let known = crate::schema().get(kind);
        let mut reply = properties.clone();
        for (rest, form) in known
            .into_iter()
            .flat_map(|known| &known.fields)
            .map(|field| (&*field.rest, &field.form))
        {
            if let Some(value) = reply.get_mut(rest) {
                self.complete(form, value);
            }
        }
        for (rest, part) in parts(kind) {
            let Some(items) = properties.get(&rest).and_then(Json::as_array) else {
                continue;
            };
            let items: Vec<_> = items.iter().map(|item| self.part(&part, item)).collect();
            let is_field = known.is_some_and(|known| {
                let mut fields = known.fields.iter();
                fields.any(|field| *field.rest == *rest && matches!(field.form, Form::Parts(_)))
            });
            if !is_field && matches!(&*rest, "pools" | "records" | ssl::PROPERTY) {
                reply.insert(rest, items.into());
                continue;
            }
            let is_links = known.is_some_and(|known| {
                let mut fields = known.fields.iter();
                fields.any(|field| *field.rest == *rest && matches!(field.form, Form::Links(_)))
            });
            if !is_links {
                reply.remove(&rest);
            }
            reply.insert(format!("{rest}Reference"), json!({ "items": items }));
        }
        reply.into()
    }

    /// An entry of a list of parts. A declaration can give only its name.
    fn part(&self, kind: &Kind, item: &Json) -> Json {
        let mut part = match item {
            Json::Object(properties) => self.reply(kind, properties),
            Json::String(name) => json!({ "name": name }),
            other => return other.clone(),
        };
        let after = crate::schema().get(kind).and_then(|known| {
            let field = known.get(known.named_after.as_deref()?)?;
            Some(field.form.targets())
        });
        if let Some(name) = part["name"].as_str() {
            part["name"] = self.name(after.unwrap_or_default(), name).into();
        }
        part
    }

    fn complete(&self, form: &Form, value: &mut Json) {
        match (form, value) {
            (Form::Links(kinds), Json::Array(items)) => {
                for item in items {
                    let name = match item {
                        Json::Object(fields) if !fields.contains_key("partition") => {
                            match fields.get_mut("name") {
                                Some(name) => name,
                                None => continue,
                            }
                        }
                        other => other,
                    };
                    if let Json::String(name) = name {
                        *name = self.name(kinds, name);
                    }
                }
            }
            (Form::Monitors(kinds), Json::String(text)) => {
                let words = text.split_whitespace().map(|word| self.name(kinds, word));
                *text = words.collect::<Vec<_>>().join(" ");
            }
            (Form::Link(kinds) | Form::Endpoint(kinds), Json::String(name)) => {
                *name = self.name(kinds, name);
            }
            _ => {}
        }
    }

    /// The full name of a declared object of these kinds, with a port if the
    /// text has one. Another text does not change.
    fn name(&self, kinds: &[Kind], text: &str) -> String {
        let kinds: BTreeSet<_> = kinds.iter().cloned().collect();
        let find = |short: &str| {
            candidates_in_code(short, self.folder)
                .into_iter()
                .find(|full| {
                    self.objects.iter().any(|object| {
                        object.name.as_deref() == Some(full) && in_kinds(&kinds, &object.kind)
                    })
                })
        };
        find(text)
            .or_else(|| {
                let (name, port) = split_port(text)?;
                find(name).map(|full| with_port(&full, port))
            })
            .unwrap_or_else(|| text.to_owned())
    }
}

/// The REST name and the kind of each list of parts.
pub(crate) fn parts(kind: &Kind) -> BTreeMap<String, Kind> {
    let fields = crate::schema()
        .get(kind)
        .into_iter()
        .flat_map(|k| &k.fields);
    let mut parts: BTreeMap<_, _> = fields
        .filter_map(|field| match &field.form {
            Form::Parts(part) => Some((field.rest.to_string(), part.clone())),
            _ => None,
        })
        .collect();
    for (word, part) in text_entries(kind) {
        let rest = match word {
            "virtual-servers" => "virtualServers",
            ssl::ENTRIES => ssl::PROPERTY,
            word => word,
        };
        parts.insert(rest.into(), part);
    }
    if kind.path() == "ltm/policy/rules" {
        for word in ["actions", "conditions"] {
            parts.insert(word.into(), Kind::new(&format!("ltm/policy/rules/{word}")));
        }
    }
    parts
}

/// Marks each field that the document does not give.
pub(crate) fn leave_unread(input: &mut Input, reply: &Json) {
    let known = crate::schema().get(&input.kind);
    if let Some(known) = known {
        let given = |name: &str| reply.get(name).is_some();
        let missing = known.fields.iter().filter(|field| {
            !given(&field.rest)
                && !given(&format!("{}Reference", field.rest))
                && !field.opposite.as_ref().is_some_and(|(_, rest)| given(rest))
                && known.named_after.as_deref() != Some(&*field.name)
        });
        for field in missing {
            // The reader of a reply gives an empty list for one that is not there.
            input.lists.remove(&*field.name);
            input.words.remove(&*field.name);
            input.not_given.insert(field.name.as_ref().into());
        }
    }
    for (rest, kind) in parts(&input.kind) {
        let items = match &reply[format!("{rest}Reference")]["items"] {
            Json::Null => &reply[&rest],
            items => items,
        };
        for item in items.as_array().into_iter().flatten() {
            let mut parts = input.parts.iter_mut();
            if let Some(part) = parts
                .find(|part| part.kind == kind && part.name.as_deref() == item["name"].as_str())
            {
                leave_unread(part, item);
            }
        }
    }
    for field in known.into_iter().flat_map(|known| &known.fields) {
        let items = match &reply[&*field.rest] {
            Json::Array(items) => &**items,
            item => std::slice::from_ref(item),
        };
        let blocks = input.blocks.get_mut(&*field.name);
        for (block, item) in blocks.into_iter().flatten().zip(items) {
            leave_unread(block, item);
        }
    }
}

#[cfg(test)]
mod tests {
    use bigip_object::{FieldState, Reason, Value};

    use super::*;
    use crate::field;

    /// The view of an application, and the object of each resource.
    struct Shop {
        view: View,
        objects: Vec<ObjectRef>,
    }

    fn read(resources: &Json) -> DeclaredView {
        let request = json!({"name": "shop", "partition": "Store", "resources": resources});
        document_view("east-a", &request).unwrap()
    }

    fn shop(resources: &Json) -> Shop {
        let DeclaredView { view, objects } = read(resources);
        let objects = objects.into_iter().map(Result::unwrap).collect();
        Shop { view, objects }
    }

    fn web() -> Shop {
        shop(&json!([
            {"kind": "tm:ltm:virtual", "properties": {
                "name": "https", "destination": "192.0.2.10:443", "pool": "web",
                "profiles": ["html", {"name": "/Common/http", "context": "all"}],
                "sourceAddressTranslation": {"type": "automap"},
            }},
            {"kind": "tm:ltm:pool", "properties": {
                "name": "web", "minActiveMembers": 1, "monitor": "/Common/http",
                "members": [{"name": "api:80", "ratio": 2}, "192.0.2.21:80"],
            }},
            {"kind": "tm:ltm:node", "properties": {"name": "api", "address": "192.0.2.20"}},
            {"kind": "tm:ltm:profile:html", "properties": {"name": "html"}},
        ]))
    }

    #[test]
    fn each_resource_is_an_object_of_its_native_kind() {
        let shop = web();
        let objects: Vec<_> = shop.objects.iter().map(ToString::to_string).collect();
        assert_eq!(
            objects,
            [
                "ltm virtual /Store/shop/https",
                "ltm pool /Store/shop/web",
                "ltm node /Store/shop/api",
                "ltm profile html /Store/shop/html",
            ]
        );
        let seen = shop.view.observations();
        assert!(shop.objects.iter().all(|key| seen.contains_key(key)));
        assert_eq!(seen.len(), 4);
        let pool = &seen[&shop.objects[1]];
        assert_eq!(&*pool.provenance.source, SOURCE);
        assert!(!pool.provenance.complete);
    }

    #[test]
    fn a_link_leads_to_an_object_of_the_document() {
        let shop = web();
        let object = |at: usize| shop.view.get(&shop.objects[at]).unwrap();
        let part = |at: usize, name: &str| {
            let mut parts = object(at).parts();
            parts
                .find(|part| part.reference().name.as_deref() == Some(name))
                .unwrap()
        };
        assert_eq!(object(0).link("default-pool").unwrap(), object(1));
        let member = part(1, "/Store/shop/api:80");
        assert_eq!(member.link("node").unwrap(), object(2));
        assert_eq!(member.value("ratio"), Some(&Value::Integer(2)));
        let html = part(0, "/Store/shop/html");
        assert_eq!(html.link("profile").unwrap(), object(3));
        let users: Vec<_> = object(1).used_by().map(|user| user.object).collect();
        assert_eq!(users, [object(0)]);
    }

    #[test]
    fn a_name_that_is_not_in_the_document_is_not_loaded() {
        let shop = shop(&json!([
            {"kind": "tm:ltm:virtual", "properties": {"name": "https", "pool": "other"}},
            {"kind": "tm:ltm:pool", "properties": {
                "name": "web", "monitor": "/Common/http and web",
            }},
        ]));
        let object = |at: usize| shop.view.get(&shop.objects[at]).unwrap();
        for (at, field, name) in [
            (0, "default-pool", "/Store/shop/other"),
            (1, "monitor", "/Common/http"),
            (1, "monitor", "/Store/shop/web"),
        ] {
            let mut links = object(at).link_states(field);
            let missing = links.find_map(|link| {
                link.err()
                    .filter(|error| error.target.as_deref() == Some(name))
            });
            assert_eq!(missing.unwrap().reason, Reason::NotLoaded, "{name}");
        }
        let field = shop.view.observations()[&shop.objects[0]].field("default-pool");
        assert_eq!(field, FieldState::Opaque("other".into()));
    }

    #[test]
    fn a_resource_with_only_a_name_has_no_known_field() {
        for known in crate::schema().kinds() {
            let kind = format!("tm:{}", known.kind.path().replace('/', ":"));
            let shop = shop(&json!([{"kind": kind, "properties": {"name": "one"}}]));
            let seen = &shop.view.observations()[&shop.objects[0]];
            let named = known.named_after.as_deref();
            let given: Vec<_> = known
                .fields
                .iter()
                .filter(|field| Some(&*field.name) != named && &*field.rest != "name")
                .filter(|field| !matches!(seen.field(&field.name), FieldState::Unread(_)))
                .map(|field| &field.name)
                .collect();
            assert!(given.is_empty(), "{kind} {given:?}");
        }
    }

    #[test]
    fn a_secret_has_no_text() {
        for password in [
            json!({"secret": "probe", "version": "1"}),
            json!("fixture-secret"),
            json!({"secret": "probe", "value": "fixture-secret"}),
            json!(["fixture-secret"]),
        ] {
            let shop = shop(&json!([
                {"kind": "tm:ltm:monitor:http", "properties": {
                    "name": "web", "password": password, "interval": 5,
                    "unknown": {"a/password": "fixture-secret", "passphrase": ["fixture-secret"]},
                }},
            ]));
            assert!(!format!("{:?}", shop.view).contains("fixture-secret"));
            let monitor = &shop.view.observations()[&shop.objects[0]];
            assert!(
                !format!("{monitor:?}").contains("fixture-secret"),
                "{monitor:?}"
            );
            assert!(matches!(monitor.field("password"), FieldState::Opaque(_)));
            assert_eq!(monitor.field("interval").value(), Some(&Value::Integer(5)));
        }
    }

    #[test]
    fn a_resource_that_is_no_object_does_not_hide_the_others() {
        let pool = |properties: Json| json!({"kind": "tm:ltm:pool", "properties": properties});
        let found = read(&json!([
            {"kind": "tm:ltm:unknown", "properties": {"name": "web"}},
            {"kind": "ltm/pool", "properties": {"name": "web"}},
            pool(json!({"name": "web"})),
            pool(json!({"name": "web"})),
            pool(json!({"name": "../web"})),
            pool(json!({"description": "fixture-secret"})),
            pool(json!("fixture-secret")),
            "fixture-secret",
            pool(json!({"name": "api"})),
        ]));
        let shown: Vec<_> = found
            .objects
            .iter()
            .map(|object| match object {
                Ok(key) => key.to_string(),
                Err(problem) => problem.code.clone(),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "bigip.declared.kind",
                "bigip.declared.kind",
                "ltm pool /Store/shop/web",
                "bigip.declared.document",
                "bigip.declared.document",
                "bigip.declared.document",
                "bigip.declared.document",
                "bigip.declared.kind",
                "ltm pool /Store/shop/api",
            ]
        );
        assert_eq!(found.view.observations().len(), 2);
        assert!(!format!("{:?}", found.objects).contains("fixture-secret"));
    }

    #[test]
    fn only_a_document_has_a_view() {
        for document in [
            json!([]),
            json!({"name": "shop", "partition": "Store"}),
            json!({"name": "a/b", "partition": "Store", "resources": []}),
            json!({"name": "shop", "resources": []}),
        ] {
            let problem = document_view("", &document).unwrap_err();
            assert_eq!(problem.code, "bigip.declared.document", "{document}");
        }
        let reply = json!({"name": "/Store/shop", "partition": "Store", "resources": [
            {"kind": "tm:ltm:pool", "properties": {"name": "web"}},
        ]});
        let found = document_view("", &reply).unwrap();
        let key = found.objects[0].as_ref().unwrap();
        assert_eq!(key.to_string(), "ltm pool /Store/shop/web");
    }

    #[test]
    fn a_policy_in_a_folder_has_its_rules_and_their_actions() {
        let shop = shop(&json!([
            {"kind": "tm:ltm:policy", "properties": {"name": "Drafts/route", "rules": [
                {"name": "api", "ordinal": 0, "actions": [{"name": "0", "forward": true}]},
            ]}},
        ]));
        let policy = shop.view.get(&shop.objects[0]).unwrap();
        let rule = policy.parts().next().unwrap();
        let action = rule.parts().next().unwrap();
        assert_eq!(
            action.to_string(),
            "ltm policy /Store/shop/Drafts/route rules api actions 0"
        );
    }

    /// Every kind with parts, so no list of a declaration gets lost.
    #[test]
    fn a_list_of_parts_is_read_for_each_kind() {
        for known in crate::schema().kinds() {
            for (rest, part) in parts(&known.kind) {
                let kind = format!("tm:{}", known.kind.path().replace('/', ":"));
                // The entry of a certificate has its own form, and a rule is
                // only in a policy.
                if rest == ssl::PROPERTY || kind == "tm:ltm:policy:rules" {
                    continue;
                }
                let shop = shop(&json!([{"kind": kind, "properties": {
                    "name": "one", rest.clone(): [{"name": "/Common/two"}],
                }}]));
                let seen = shop.view.get(&shop.objects[0]).unwrap();
                assert!(seen.parts().any(|p| *p.kind() == part), "{kind} {rest}");
            }
        }
    }

    #[test]
    fn a_field_that_the_document_does_not_give_is_unread() {
        let shop = web();
        let seen = shop.view.observations();
        let pool = &seen[&shop.objects[1]];
        assert_eq!(
            pool.field("min-active-members").value(),
            Some(&Value::Integer(1))
        );
        let member = pool
            .parts
            .values()
            .find(|part| part.key.name.as_deref() == Some("/Store/shop/api:80"))
            .unwrap();
        for (object, name) in [
            (pool, "load-balancing-mode"),
            (member, "session"),
            (&seen[&shop.objects[2]], "monitor"),
        ] {
            let problem = field::value(object, name).unwrap_err();
            assert_eq!(problem.code, field::NOT_PROVIDED);
            assert!(problem.message.contains("the document does not give it"));
        }
    }
}

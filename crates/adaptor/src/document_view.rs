// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The native objects of an engine document, as a view with types and links.

mod compare;

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use bigip_application::document::{
    Deployed, DeployedName, DeployedObject, DeployedProperty, Given, Schema, Unmapped,
};
use bigip_call::{Class, Problem};
use bigip_object::catalogue::Part;
use bigip_object::{Form, Kind, ObjectRef, View};
use serde_json::{Map, Value as Json, json};

pub use self::compare::{DocumentChanges, Effect, FieldChange, Unclear};
use crate::codec::declared::{leave_unread, parts};
use crate::codec::{in_no_folder, rest};
use crate::{Batch, Joined, Native, Reach, Read};

/// The source of the observations in a [`DocumentView`].
pub const SOURCE: &str = "document";

const NO_DEVICE: &str = "bigip.document.device";

/// The native objects that an engine document sets.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DocumentView {
    pub view: View,
    /// Each object, in the order of the document. A block with more than one
    /// object has the main one first.
    pub objects: Vec<DocumentObject>,
    /// Each property that sets a native field.
    pub properties: Vec<DocumentProperty>,
    /// Each property that no native field is known for, such as those of a
    /// licence. Nothing here shows what it does to the device.
    pub unmapped: Vec<Unmapped>,
}

/// A native object that a block of a document sets.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DocumentObject {
    /// The JSON pointer of the block, such as `/Common/internal`. A block whose
    /// name is a secret has a name such as `hidden-1` in each pointer.
    pub block: String,
    /// The object, or the reason why the view does not have it.
    pub key: Result<ObjectRef, Problem>,
    /// The name is a secret, as for an SNMP community. The key has another name,
    /// so the device does not have it.
    pub hidden: bool,
}

/// A property of a document that sets a native field.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DocumentProperty {
    /// The JSON pointer of the property, such as `/Common/internal/mtu`.
    pub path: String,
    /// The place of its object in [`DocumentView::objects`].
    pub object: usize,
    /// The name of the field, such as `mtu`. `name` is the name of the object.
    pub field: String,
    /// The rest of the path in a block or a list, such as `0/tagged`.
    pub inner: Option<String>,
    /// The entry of a list that is an object in the view, such as an entry of a
    /// route map. The first step of `inner` is then its number.
    pub part: Option<ObjectRef>,
    pub given: Given,
}

impl DocumentProperty {
    /// The name of the field in its object, or in the entry of the list.
    #[must_use]
    pub fn own_field(&self) -> &str {
        let inner = self.inner.as_deref().filter(|_| self.part.is_some());
        inner
            .and_then(|inner| inner.split('/').nth(1))
            .unwrap_or(&self.field)
    }

    fn is_name(&self) -> bool {
        self.own_field() == "name"
    }
}

impl DocumentView {
    /// The objects that a block sets, the main one first.
    pub fn objects_at<'v>(&'v self, block: &'v str) -> impl Iterator<Item = &'v DocumentObject> {
        self.objects.iter().filter(move |one| one.block == block)
    }

    /// The object and the field that a property sets. With them, find the same
    /// field in a view of the device.
    pub fn fields_at<'v>(
        &'v self,
        path: &'v str,
    ) -> impl Iterator<Item = (&'v DocumentObject, &'v DocumentProperty)> {
        let all = self.properties.iter().filter(move |one| one.path == path);
        all.map(|one| (&self.objects[one.object], one))
    }
}

/// The native objects of a document of any engine that has them.
#[derive(Clone, Debug)]
pub struct NativeObjects {
    pub view: View,
    /// The objects of each block, the main one first, by the JSON pointer of
    /// the block. For the pointer of a block whose name is a secret, see
    /// [`DocumentObject::block`].
    pub blocks: BTreeMap<String, Vec<Result<ObjectRef, Problem>>>,
}

/// The native objects of a document of the Declarative API or of DO, or `None`
/// for an engine whose documents have none.
///
/// `device` is the name of the object of the device itself, see
/// [`document_view`]. A document of the Declarative API needs none.
///
/// # Errors
/// The document is not one of the engine, or its objects do not make a view.
pub fn native_objects(
    engine: &str,
    authority: &str,
    document: &Json,
    device: Option<&str>,
) -> Result<Option<NativeObjects>, Problem> {
    let mut blocks: BTreeMap<String, Vec<_>> = BTreeMap::new();
    let view = match engine {
        "declarative-api" => {
            let found = crate::codec::declared::document_view(authority, document)?;
            for (at, object) in found.objects.into_iter().enumerate() {
                blocks.insert(format!("/resources/{at}"), vec![object]);
            }
            found.view
        }
        "do" => {
            let found = document_view(Schema::onboarding(), authority, document, device)?;
            for object in found.objects {
                blocks.entry(object.block).or_default().push(object.key);
            }
            found.view
        }
        _ => return Ok(None),
    };
    Ok(Some(NativeObjects { view, blocks }))
}

/// Makes the view of an engine document, without a device. Each object has the
/// types and the links of its native kind.
///
/// `device` is the name of the object of the device itself, such as
/// `/Common/bigip1.example.test`. A document can set its fields, but does not
/// name it. Without the name, such an object has a reason and no key.
///
/// A field that the document does not give is unread, because the engine has a
/// default for it or keeps the value of the device. The value of a secret is
/// opaque and has no text, and an SNMP community has a name such as `hidden-1`.
///
/// ```
/// use bigip_adaptor::document_view::document_view;
/// use bigip_application::document::Schema;
///
/// // The self IP address names its VLAN without a folder.
/// let document = serde_json::json!({
///     "class": "Device", "schemaVersion": "1.0.0", "Common": {
///         "class": "Tenant",
///         "internal": {"class": "VLAN", "tag": 10, "interfaces": [{"name": "1.1"}]},
///         "own": {"class": "SelfIp", "address": "192.0.2.5/24", "vlan": "internal"},
///     },
/// });
/// let found = document_view(Schema::onboarding(), "east-a", &document, None)?;
///
/// // Go from the block to the object, and follow its link to the VLAN.
/// let own = found.objects_at("/Common/own").next().unwrap().key.clone()?;
/// let vlan = found.view.get(&own).unwrap().link("vlan").unwrap();
/// assert_eq!(vlan.name().as_deref(), Some("/Common/internal"));
///
/// // Go from a property to its native field.
/// let (_, tag) = found.fields_at("/Common/internal/tag").next().unwrap();
/// assert_eq!(tag.field, "tag");
/// # Ok::<_, bigip_call::Problem>(())
/// ```
///
/// # Errors
/// The native objects do not make a view.
pub fn document_view(
    schema: &Schema,
    authority: &str,
    document: &Json,
    device: Option<&str>,
) -> Result<DocumentView, Problem> {
    let Deployed {
        objects,
        properties,
        unmapped,
        ..
    } = schema.deployed(document);
    let mut natives: BTreeMap<ObjectRef, Json> = BTreeMap::new();
    let mut found = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        let own = properties.iter().filter(|one| one.object == at);
        let key = key(object, device);
        if let Ok(key) = &key {
            let reply = reply(&key.kind, "", &object.fields);
            let native = natives.entry(key.clone()).or_insert_with(|| json!({}));
            merge(native, reply);
            hide(native, key, own);
        }
        found.push(DocumentObject {
            block: object.block.clone(),
            key,
            hidden: object.hidden,
        });
    }
    let inputs = natives.iter().map(|(key, reply)| native(key, reply));
    let batch = Batch {
        inputs: inputs.collect::<Result<_, _>>()?,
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
    let properties = properties.into_iter().map(|one| {
        let key = found[one.object].key.as_ref().ok();
        let part = key.and_then(|key| part(&view, key, &objects[one.object], &one.field));
        property(one, part)
    });
    Ok(DocumentView {
        properties: properties.collect(),
        view,
        objects: found,
        unmapped,
    })
}

/// DO gives an entry without a name its number.
fn entry_name(entry: Option<&Json>, at: &str) -> String {
    match entry.and_then(|entry| entry.get("name")) {
        Some(Json::String(name)) => name.clone(),
        Some(name) => name.to_string(),
        None => at.to_owned(),
    }
}

/// The entry of a list that a field is in, if the view has it as an object.
fn part(
    view: &View,
    key: &ObjectRef,
    object: &DeployedObject,
    field: &[String],
) -> Option<ObjectRef> {
    let [list, at, _, ..] = field else {
        return None;
    };
    let schema = crate::schema().get(&key.kind)?;
    let rest = schema
        .get(list)
        .map_or_else(|| camel(list), |known| known.rest.to_string());
    let kind = parts(&key.kind).remove(&rest)?;
    let entry = object.fields.get(list)?.get(at.parse::<usize>().ok()?);
    let name = entry_name(entry, at);
    let mut entries = view.observation(key)?.parts.values();
    let entry = entries.find(|one| {
        one.key.kind == kind
            && one
                .key
                .name
                .as_deref()
                .is_some_and(|own| own == name || own.strip_prefix("/Common/") == Some(&name))
    })?;
    Some(entry.key.clone())
}

fn property(property: DeployedProperty, part: Option<ObjectRef>) -> DocumentProperty {
    let mut steps = property.field.into_iter();
    let field = steps.next().unwrap_or_default();
    let inner = steps.collect::<Vec<_>>().join("/");
    DocumentProperty {
        path: property.path,
        object: property.object,
        field,
        inner: (!inner.is_empty()).then_some(inner),
        part,
        given: property.given,
    }
}

/// The object of a block. The kinds are in the catalogue, which a test shows.
fn key(object: &DeployedObject, device: Option<&str>) -> Result<ObjectRef, Problem> {
    let kind = Kind::new(&object.kind);
    let unnamed = |code: &str, message: &str| {
        Problem::new(Class::Invalid, code, message).target(object.path.clone())
    };
    let name = match &object.name {
        DeployedName::Only => String::new(),
        DeployedName::Device => device
            .ok_or_else(|| {
                unnamed(
                    NO_DEVICE,
                    "the document does not name the device that it configures",
                )
            })?
            .to_owned(),
        DeployedName::Given { name, .. } if in_no_folder(std::slice::from_ref(&kind)) => {
            name.clone()
        }
        DeployedName::Given { name, folder } => format!("/{folder}/{name}"),
        _ => {
            return Err(unnamed(
                "bigip.document.name",
                "the document does not give the name of this object",
            ));
        }
    };
    Ok(ObjectRef::new(kind, &name))
}

fn native(key: &ObjectRef, reply: &Json) -> Result<Native, Problem> {
    let mut reply = reply.clone();
    reply["fullPath"] = json!(key.name.as_deref().unwrap_or_default());
    let mut native = rest::native(&key.kind, &reply)?;
    native.revision = None;
    leave_unread(&mut native.input, &reply);
    Ok(native)
}

/// Two blocks can set fields of one object, such as those of the device.
fn merge(into: &mut Json, from: Map<String, Json>) {
    into.as_object_mut()
        .expect("the reply is an object")
        .extend(from);
}

/// Gives each secret an empty object, which the reader keeps as an opaque value.
fn hide<'p>(
    reply: &mut Json,
    key: &ObjectRef,
    properties: impl Iterator<Item = &'p DeployedProperty>,
) {
    let name = key.name.as_deref().unwrap_or_default();
    let is_secret_variable = bigip_planner::variables::is_variable(&key.kind)
        && bigip_call::secret::is_secret_variable(name, None);
    for property in properties {
        if let [field] = &property.field[..]
            && (property.given == Given::Secret || is_secret_variable && field == "value")
        {
            reply[&*rest_name(&key.kind, field)] = json!({});
        }
    }
}

/// The members of the blocks in the catalogue: the form and the REST name.
static MEMBERS: LazyLock<HashMap<String, (bool, String)>> = LazyLock::new(|| {
    let mut members: HashMap<String, (bool, String)> = HashMap::new();
    for record in crate::catalogue().records_of(Part::Model, "member") {
        let is_list = matches!(record.get("form"), Some("blocks" | "structure"));
        members.entry(record.id.to_string()).or_default().0 = is_list;
    }
    for record in crate::catalogue().records_of(Part::Rest, "member") {
        if let Some(name) = record.get("name") {
            name.clone_into(&mut members.entry(record.id.to_string()).or_default().1);
        }
    }
    members
});

fn camel(name: &str) -> String {
    let mut words = name.split('-');
    let mut camel = words.next().unwrap_or_default().to_owned();
    for word in words {
        let (first, rest) = word.split_at(word.len().min(1));
        camel.push_str(&first.to_ascii_uppercase());
        camel.push_str(rest);
    }
    camel
}

/// The REST name of a field, or of a member of a block by its path.
fn rest_name(kind: &Kind, path: &str) -> String {
    let field = crate::schema().get(kind).and_then(|known| known.get(path));
    let member = MEMBERS.get(&format!("{}#{path}", kind.path()));
    match (field, member) {
        (Some(field), _) => field.rest.to_string(),
        (None, Some((_, name))) if !name.is_empty() => name.clone(),
        _ => camel(path.rsplit('/').next().unwrap_or(path)),
    }
}

/// The fields in the form of a REST reply, with full names in the links.
fn reply(kind: &Kind, above: &str, fields: &Map<String, Json>) -> Map<String, Json> {
    let entries = parts(kind);
    let mut reply = Map::new();
    for (name, value) in fields {
        let path = if above.is_empty() {
            name.clone()
        } else {
            format!("{above}/{name}")
        };
        let rest = rest_name(kind, &path);
        if above.is_empty()
            && let (Some(part), Json::Array(items)) = (entries.get(&rest), value)
        {
            let blocks = items.iter().filter_map(Json::as_object).enumerate();
            let items = blocks.map(|(at, item)| {
                let mut entry = self::reply(part, "", item);
                let name = entry_name(items.get(at), &at.to_string());
                entry.insert("name".into(), name.into());
                entry
            });
            let items: Vec<_> = items.collect();
            reply.insert(format!("{rest}Reference"), json!({ "items": items }));
            continue;
        }
        let known = crate::schema().get(kind).and_then(|known| known.get(&path));
        if let Some((_, opposite)) = known.and_then(|field| field.opposite.as_ref())
            && *value == Json::Bool(false)
        {
            reply.insert(opposite.to_string(), true.into());
            continue;
        }
        let is_list = MEMBERS
            .get(&format!("{}#{path}", kind.path()))
            .is_some_and(|(is_list, _)| *is_list);
        let value = match value {
            Json::Object(block) => {
                let block: Json = self::reply(kind, &path, block).into();
                if is_list { json!([block]) } else { block }
            }
            Json::Array(items) => {
                let items = items.iter().map(|item| match item {
                    Json::Object(block) => self::reply(kind, &path, block).into(),
                    item => item.clone(),
                });
                items.collect::<Vec<_>>().into()
            }
            value => value.clone(),
        };
        reply.insert(rest, known.map_or(value.clone(), |field| fit(field, value)));
    }
    reply
}

/// The value in the form that a REST reply has for the field.
fn fit(field: &bigip_object::Field, value: Json) -> Json {
    let kinds = field.form.targets();
    let full = |name: &str| {
        let is_word = matches!(name, "" | "none" | "all")
            || field.keywords.iter().any(|word| **word == *name);
        if kinds.is_empty() || is_word || name.starts_with('/') || in_no_folder(kinds) {
            name.to_owned()
        } else {
            format!("/Common/{name}")
        }
    };
    match (&field.form, value) {
        (Form::Link(_), Json::String(name)) => full(&name).into(),
        (Form::Links(_), Json::Array(items)) => {
            let items = items.into_iter().map(|item| match item {
                Json::String(name) => full(&name).into(),
                item => item,
            });
            items.collect::<Vec<Json>>().into()
        }
        (Form::Monitors(_), Json::Array(items)) => {
            let names = items.iter().filter_map(Json::as_str).map(full);
            names.collect::<Vec<_>>().join(" and ").into()
        }
        (Form::Integer, Json::String(text)) => {
            text.parse::<i64>().map_or_else(|_| text.into(), Json::from)
        }
        (_, value) => value,
    }
}

#[cfg(test)]
mod tests {
    use bigip_object::{FieldState, Value};

    use super::*;

    fn read(objects: &Json, device: Option<&str>) -> DocumentView {
        let mut common = json!({"class": "Tenant"});
        let own = objects.as_object().unwrap().clone();
        common.as_object_mut().unwrap().extend(own);
        let document = json!({"class": "Device", "schemaVersion": "1.0.0", "Common": common});
        document_view(Schema::onboarding(), "east-a", &document, device).unwrap()
    }

    fn field(found: &DocumentView, block: &str, at: usize, name: &str) -> FieldState {
        let key = found.objects_at(block).nth(at).unwrap().key.clone();
        found.view.observations()[&key.unwrap()].field(name)
    }

    #[test]
    fn a_property_has_the_native_type_and_a_link_leads_to_its_object() {
        let found = read(
            &json!({
                "internal": {"class": "VLAN", "tag": 10, "mtu": 1450, "interfaces": [
                    {"name": "1.1", "tagged": false}
                ]},
                "own": {"class": "SelfIp", "address": "192.0.2.5/24", "vlan": "internal",
                    "trafficGroup": "traffic-group-local-only", "allowService": ["tcp:443"]},
                "one": {"class": "RouteDomain", "id": 1, "vlans": ["internal"], "strict": true},
            }),
            None,
        );
        assert_eq!(
            field(&found, "/Common/internal", 0, "mtu").value(),
            Some(&Value::Integer(1450))
        );
        let own = found
            .objects_at("/Common/own")
            .next()
            .unwrap()
            .key
            .clone()
            .unwrap();
        let vlan = found.view.get(&own).unwrap().link("vlan").unwrap();
        assert_eq!(vlan.to_string(), "net vlan /Common/internal");
        let users: Vec<_> = vlan.used_by().map(|user| user.object.to_string()).collect();
        assert!(users.contains(&"net self /Common/own".into()), "{users:?}");
        let strict = field(&found, "/Common/one", 0, "strict");
        assert_eq!(strict.value(), Some(&Value::from("enabled")));
        assert!(matches!(
            field(&found, "/Common/internal", 0, "failsafe"),
            FieldState::Unread(_)
        ));
    }

    #[test]
    fn the_entries_of_a_list_are_objects() {
        let found = read(
            &json!({
                "map": {"class": "RouteMap", "entries": [
                    {"name": 10, "action": "permit", "match": {"asPath": "path"}},
                ]},
                "web": {"class": "GSLBServer", "dataCenter": "east", "monitors": ["http"],
                    "devices": [{"address": "192.0.2.7"}],
                    "virtualServers": [{"address": "192.0.2.8", "port": 443, "enabled": false}]},
            }),
            None,
        );
        let parts = |block: &str| {
            let key = found.objects_at(block).next().unwrap().key.clone().unwrap();
            let object = found.view.get(&key).unwrap();
            object
                .parts()
                .map(|part| part.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            parts("/Common/map"),
            ["net routing route-map /Common/map entries 10"]
        );
        assert_eq!(parts("/Common/web").len(), 2);
    }

    #[test]
    fn a_secret_has_no_text() {
        let found = read(
            &json!({
                "public": {"class": "SnmpCommunity", "name": "fixture-secret"},
                "remote": {"class": "Authentication", "enabledSourceType": "tacacs", "tacacs": {
                    "secret": "fixture-secret", "servers": ["192.0.2.1"], "service": "ppp",
                }},
                "one": {"class": "User", "userType": "regular", "password": "fixture-secret"},
            }),
            None,
        );
        assert!(!format!("{found:?}").contains("fixture-secret"));
        assert!(!format!("{:?}", found.view.observations()).contains("fixture-secret"));
        let password = field(&found, "/Common/one", 0, "password");
        assert!(matches!(password, FieldState::Opaque(_)), "{password:?}");
    }

    #[test]
    fn the_device_itself_needs_a_name() {
        let objects = json!({
            "sync": {"class": "ConfigSync", "configsyncIp": "192.0.2.5"},
            "ha": {"class": "FailoverUnicast", "address": "192.0.2.5", "port": 1026},
        });
        let found = read(&objects, None);
        let problem = found.objects[0].key.clone().unwrap_err();
        assert_eq!(problem.code, "bigip.document.device");
        let found = read(&objects, Some("/Common/bigip1.example.test"));
        assert_eq!(found.view.observations().len(), 1);
        let address = field(&found, "/Common/sync", 0, "configsync-ip");
        assert_eq!(
            address.value(),
            Some(&Value::Address("192.0.2.5".parse().unwrap()))
        );
    }
}

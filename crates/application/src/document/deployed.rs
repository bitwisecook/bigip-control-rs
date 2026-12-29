// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The native objects that a document sets, and the native field of each
//! property.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::{Map, Value};

use super::check::{join, property};
use super::values::Hidden;
use super::{NameSource, ObjectFacts, Schema, Shape, Type};

/// The native objects of a document.
#[derive(Clone, Debug, Default)]
pub struct Deployed {
    /// In the order of the document. A block with more than one object has the
    /// main one first.
    pub objects: Vec<DeployedObject>,
    /// Each property with a native field, in the order of the document.
    pub properties: Vec<DeployedProperty>,
    /// Each property without a native field, in the order of the document.
    pub unmapped: Vec<Unmapped>,
}

/// A property of a document that no native field is known for. The engine can
/// use the value in another way, such as for the folder of an object.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Unmapped {
    /// The class of the block that has the property.
    pub class: String,
    /// The JSON pointer of the property.
    pub path: String,
}

/// A native object that a document sets.
#[derive(Clone, Debug)]
pub struct DeployedObject {
    /// The JSON pointer of the block with the class. A block whose name is a
    /// secret has a name such as `hidden-1` in each pointer.
    pub block: String,
    /// The JSON pointer of the part that sets the object. It is the block itself
    /// for the main object of most classes.
    pub path: String,
    pub kind: String,
    pub name: DeployedName,
    /// The name is a secret, and `name` has another text in its place.
    pub hidden: bool,
    /// The name that is a secret. Use it only to find the object in a view of
    /// the device, never in a request, a path or a message.
    pub secret_name: Option<Hidden<String>>,
    /// The fields that the document gives, by their native names. A secret and
    /// a packed value are not here.
    pub fields: Map<String, Value>,
}

/// The name of a native object that a document sets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "by", rename_all = "snake_case")]
#[non_exhaustive]
pub enum DeployedName {
    /// The kind has only one object.
    Only,
    /// The device itself. The document does not name it.
    Device,
    /// The name, and the folder for a kind that has folders.
    Given { name: String, folder: String },
    /// The document gives no text for the name.
    Missing,
}

/// A property of a document that sets a native field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeployedProperty {
    /// The JSON pointer of the property.
    pub path: String,
    /// The place of its object in [`Deployed::objects`].
    pub object: usize,
    /// The names from the object to the field. A number is an entry of a list.
    pub field: Vec<String>,
    pub given: Given,
}

/// What a document gives for a native field.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Given {
    /// The value, or a block whose properties have the values.
    Value,
    /// A secret, which has no value here.
    Secret,
    /// The native field has the value inside another text.
    Packed,
}

/// The native field of the property that has a block.
#[derive(Clone)]
struct Place {
    object: usize,
    /// Such as `net/vlan#interfaces`.
    field: String,
    steps: Vec<String>,
}

/// The rest of a field below the field of its place.
fn below<'f>(place: &str, field: &'f str) -> Option<&'f str> {
    let entries = format!("{}#", place.replace('#', "/"));
    field
        .strip_prefix(&entries)
        .or_else(|| field.strip_prefix(place)?.strip_prefix('/'))
}

fn class_of(map: &Map<String, Value>) -> &str {
    map.get("class").and_then(Value::as_str).unwrap_or_default()
}

struct Walk<'a> {
    schema: &'a Schema,
    document: &'a Value,
    /// The declaration that a pointer in the document starts at.
    base: &'a Value,
    /// The part of the list that each object is an entry of.
    entries: HashMap<usize, String>,
    /// The number of the names that are secrets.
    hidden: usize,
    /// The class of the block that the walk is in.
    class: &'a str,
    found: Deployed,
}

impl Schema {
    /// The native objects that a document sets. A class without a native object
    /// is not there. A value that is a pointer has the value that it names.
    #[must_use]
    pub fn deployed(&self, document: &Value) -> Deployed {
        let inner = &document["declaration"];
        let mut walk = Walk {
            schema: self,
            document,
            base: if inner.is_object() { inner } else { document },
            entries: HashMap::new(),
            hidden: 0,
            class: "",
            found: Deployed::default(),
        };
        walk.search(&self.root, document, "", "");
        walk.found
    }

    /// Whether the value at a pointer below a value is a secret.
    fn is_secret_at(&self, shape: &Shape, value: &Value, steps: &[&str]) -> bool {
        if shape.secret {
            return true;
        }
        let Some((first, rest)) = steps.split_first() else {
            return false;
        };
        match (shape.sort, value) {
            (Type::Choice, _) => self
                .chosen(shape.of.shapes(), value)
                .is_some_and(|shape| self.is_secret_at(shape, value, steps)),
            (Type::List | Type::Map, _) => {
                let entry = match value {
                    Value::Array(values) => {
                        first.parse::<usize>().ok().and_then(|at| values.get(at))
                    }
                    value => value.get(first),
                };
                let mut shapes = shape.of.shapes().iter();
                entry.is_some_and(|entry| shapes.any(|one| self.is_secret_at(one, entry, rest)))
            }
            (Type::Block, Value::Object(map)) => {
                let blocks = self.blocks(shape, map);
                let others = blocks.iter().find_map(|block| block.others.as_deref());
                property(&blocks, first)
                    .or(others)
                    .zip(map.get(*first))
                    .is_some_and(|(shape, value)| self.is_secret_at(shape, value, rest))
            }
            _ => false,
        }
    }
}

impl<'a> Walk<'a> {
    /// Finds each block whose class has native objects.
    fn search(&mut self, shape: &'a Shape, value: &'a Value, path: &str, key: &str) {
        let shape = match shape.sort {
            Type::Choice => self.schema.chosen(shape.of.shapes(), value),
            _ => Some(shape),
        };
        let (Some(shape), Value::Object(map)) = (shape, value) else {
            return;
        };
        if shape.sort != Type::Block {
            return;
        }
        let blocks = self.schema.blocks(shape, map);
        let with_objects = blocks.iter().rev().find(|block| !block.objects.is_empty());
        if let Some(facts) = with_objects.map(|block| &block.objects) {
            self.class(&blocks, facts, map, path, key);
            return;
        }
        let others = blocks.iter().find_map(|block| block.others.as_deref());
        for (name, value) in map {
            if !value.is_object() {
                self.class = class_of(map);
                self.unmapped(name, &join(path, name));
            } else if let Some(shape) = property(&blocks, name).or(others) {
                self.search(shape, value, &join(path, name), name);
            }
        }
    }

    fn class(
        &mut self,
        blocks: &[&'a Shape],
        facts: &[ObjectFacts],
        map: &'a Map<String, Value>,
        path: &str,
        key: &str,
    ) {
        let first = self.found.objects.len();
        self.class = class_of(map);
        let hidden = blocks.iter().any(|block| block.secret_name);
        let secret_name = hidden.then(|| Hidden(key.to_owned()));
        let (key, path) = if hidden {
            self.hidden += 1;
            let key = format!("hidden-{}", self.hidden);
            let above = path.rsplit_once('/').map_or("", |(above, _)| above);
            let path = join(above, &key);
            (key, path)
        } else {
            (key.to_owned(), path.to_owned())
        };
        let path = &*path;
        for fact in facts {
            for (scope, own) in self.scopes(blocks, fact, map, path) {
                let name = match fact.name {
                    NameSource::Only => DeployedName::Only,
                    NameSource::Device => DeployedName::Device,
                    NameSource::Key => self.named(fact, map, &key),
                    NameSource::Fixed => self.named(fact, map, fact.from.as_deref().unwrap_or("")),
                    NameSource::Property => {
                        let name = scope.rsplit('/').next().unwrap_or_default();
                        self.named(fact, map, &name.replace("~1", "/").replace("~0", "~"))
                    }
                    NameSource::Value => {
                        let name = fact.from.as_ref().and_then(|from| own?.get(from));
                        name.and_then(Value::as_str)
                            .map_or(DeployedName::Missing, |name| self.named(fact, map, name))
                    }
                };
                let mut fields = Map::new();
                if let Some(entry) = &fact.entry {
                    self.entries.insert(self.found.objects.len(), entry.clone());
                    fields.insert(entry.clone(), serde_json::json!([{ "name": key }]));
                }
                self.found.objects.push(DeployedObject {
                    block: path.to_owned(),
                    path: scope,
                    kind: fact.kind.clone(),
                    name,
                    hidden,
                    secret_name: secret_name.clone(),
                    fields,
                });
            }
        }
        self.block(blocks, map, path, first, None);
    }

    fn unmapped(&mut self, name: &str, path: &str) {
        // The rest is for the engine, not for the device.
        let own = self.schema.names.partition.as_deref().unwrap_or_default();
        let is_inside = path.split('/').any(|step| step == own);
        if is_inside && !matches!(name, "class" | "label") {
            self.found.unmapped.push(Unmapped {
                class: self.class.to_owned(),
                path: path.to_owned(),
            });
        }
    }

    /// The parts of a class that set an object, with the block that has its name.
    fn scopes(
        &self,
        blocks: &[&Shape],
        fact: &ObjectFacts,
        map: &'a Map<String, Value>,
        path: &str,
    ) -> Vec<(String, Option<&'a Map<String, Value>>)> {
        if fact.name == NameSource::Property {
            let own = map.keys().filter(|name| property(blocks, name).is_none());
            return own.map(|name| (join(path, name), Some(map))).collect();
        }
        let Some(at) = &fact.at else {
            return vec![(path.to_owned(), Some(map))];
        };
        let names = at.strip_suffix("[]").unwrap_or(at);
        let scope = names
            .split('.')
            .fold(path.to_owned(), |path, name| join(&path, name));
        match self.document.pointer(&scope) {
            None => vec![],
            Some(Value::Array(values)) if at.ends_with("[]") => {
                let entries = values.iter().enumerate();
                entries
                    .map(|(at, one)| (join(&scope, &at.to_string()), one.as_object()))
                    .collect()
            }
            Some(value) => vec![(scope, value.as_object())],
        }
    }

    fn named(&self, fact: &ObjectFacts, map: &Map<String, Value>, name: &str) -> DeployedName {
        let mut folders = fact.folders.iter();
        let folder = folders.find(|(flag, _)| map.get(*flag) == Some(&Value::Bool(true)));
        let own = self.schema.names.partition.as_deref().unwrap_or_default();
        DeployedName::Given {
            name: format!("{name}{}", fact.suffix.as_deref().unwrap_or_default()),
            folder: folder.map_or(own, |(_, folder)| folder).to_owned(),
        }
    }

    fn block(
        &mut self,
        blocks: &[&'a Shape],
        map: &'a Map<String, Value>,
        path: &str,
        first: usize,
        place: Option<&Place>,
    ) {
        let others = blocks.iter().find_map(|block| block.others.as_deref());
        for (name, value) in map {
            if let Some(shape) = property(blocks, name).or(others) {
                self.property(shape, value, (&join(path, name), name), first, place);
            }
        }
    }

    fn property(
        &mut self,
        shape: &'a Shape,
        value: &'a Value,
        (path, name): (&str, &str),
        first: usize,
        place: Option<&Place>,
    ) {
        if shape.field.is_empty() {
            let is_leaf = match value {
                Value::Object(_) => false,
                Value::Array(values) => !values.iter().any(Value::is_object),
                _ => true,
            };
            if is_leaf {
                self.unmapped(name, path);
            }
            self.inside(shape, value, path, first, place);
        }
        for field in &shape.field {
            let field = match place {
                Some(place) if field.starts_with('/') => format!("{}{field}", place.field),
                _ => field.clone(),
            };
            let Some(mut place) = self.place(&field, path, name, first, place) else {
                continue;
            };
            let given = if shape.secret {
                Given::Secret
            } else if shape.packed {
                Given::Packed
            } else {
                self.set(shape, value, &place)
            };
            place.steps.retain(|step| !step.starts_with('='));
            self.found.properties.push(DeployedProperty {
                path: path.to_owned(),
                object: place.object,
                field: place.steps.clone(),
                given,
            });
            if given == Given::Value {
                self.inside(shape, value, path, first, Some(&place));
            }
        }
    }

    /// Goes on into a block, or into the blocks of a list.
    fn inside(
        &mut self,
        shape: &'a Shape,
        value: &'a Value,
        path: &str,
        first: usize,
        place: Option<&Place>,
    ) {
        match (shape.sort, value) {
            (Type::Choice, _) => {
                if let Some(shape) = self.schema.chosen(shape.of.shapes(), value) {
                    self.inside(shape, value, path, first, place);
                }
            }
            (Type::List, Value::Array(values)) => {
                for (at, value) in values.iter().enumerate() {
                    let entry = place.cloned().map(|mut place| {
                        place.steps.push(at.to_string());
                        place
                    });
                    for shape in shape.of.shapes() {
                        self.inside(
                            shape,
                            value,
                            &join(path, &at.to_string()),
                            first,
                            entry.as_ref(),
                        );
                    }
                }
            }
            (Type::Block, Value::Object(map)) => {
                let blocks = self.schema.blocks(shape, map);
                self.block(&blocks, map, path, first, place);
            }
            _ => {}
        }
    }

    /// The object that has a field, and the place of the field in it.
    fn place(
        &self,
        field: &str,
        path: &str,
        name: &str,
        first: usize,
        place: Option<&Place>,
    ) -> Option<Place> {
        if let Some(place) = place {
            let mut inner = place.clone();
            if place.field == field {
                // The name of the property is the name of an entry.
                let entries = self.value_at(place).and_then(Value::as_array);
                let at = entries.map_or(0, Vec::len);
                inner.steps.extend([at.to_string(), format!("={name}")]);
                return Some(inner);
            }
            if let Some(rest) = below(&place.field, field) {
                inner.steps.extend(rest.split('/').map(str::to_owned));
                field.clone_into(&mut inner.field);
                return Some(inner);
            }
        }
        let (kind, rest) = field.split_once('#')?;
        let objects = self.found.objects.iter().enumerate().skip(first);
        let (object, _) = objects
            .filter(|(_, one)| {
                let inside = path.strip_prefix(&one.path);
                one.kind == kind
                    && inside.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
            .max_by_key(|(_, one)| one.path.len())?;
        let mut steps: Vec<_> = rest.split('/').map(str::to_owned).collect();
        if self.entries.get(&object) == Some(&steps[0]) {
            steps.insert(1, "0".into());
        }
        Some(Place {
            object,
            field: field.to_owned(),
            steps,
        })
    }

    fn value_at(&self, place: &Place) -> Option<&Value> {
        let fields = &self.found.objects[place.object].fields;
        let (first, rest) = place.steps.split_first()?;
        rest.iter()
            .try_fold(fields.get(first)?, |value, step| match value {
                Value::Array(values) => values.get(step.parse::<usize>().ok()?),
                value => value.get(step),
            })
    }

    /// Puts the value in the fields of its object.
    fn set(&mut self, shape: &Shape, value: &Value, place: &Place) -> Given {
        // The name of the object itself is not a field.
        if place.steps == ["name"] {
            return Given::Value;
        }
        let Some(value) = self.native(shape, value) else {
            return Given::Secret;
        };
        let object = &mut self.found.objects[place.object].fields;
        let mut steps = place.steps.iter();
        let first = steps.next().expect("a field has a name");
        let mut slot = object.entry(first.clone()).or_insert(Value::Null);
        for step in steps {
            slot = match (step.parse::<usize>(), step.strip_prefix('=')) {
                (_, Some(name)) => {
                    slot["name"] = name.into();
                    return Given::Value;
                }
                (Ok(at), _) => {
                    if !slot.is_array() {
                        *slot = Value::Array(vec![]);
                    }
                    let entries = slot.as_array_mut().expect("it is a list");
                    entries.resize(entries.len().max(at + 1), Value::Null);
                    &mut entries[at]
                }
                (Err(_), None) => {
                    if !slot.is_object() {
                        *slot = Value::Object(Map::new());
                    }
                    &mut slot[step]
                }
            };
        }
        *slot = value;
        Given::Value
    }

    /// The value in the words of the device. `None` for a secret. A block has
    /// its properties later.
    fn native(&self, shape: &Shape, value: &Value) -> Option<Value> {
        Some(match value {
            Value::Object(_) => Value::Object(Map::new()),
            Value::Array(values) => {
                let values = values.iter().map(|value| self.native(shape, value));
                let values = values.collect::<Option<Vec<_>>>()?;
                match &shape.join {
                    Some(between) => {
                        let texts = values.iter().filter_map(Value::as_str);
                        texts.collect::<Vec<_>>().join(between).into()
                    }
                    None => Value::Array(values),
                }
            }
            Value::Number(number) => match (shape.divide, number.as_u64()) {
                (Some(by), Some(all)) if all.is_multiple_of(by.into()) => {
                    (all / u64::from(by)).into()
                }
                (Some(by), _) => (number.as_f64()? / f64::from(by)).into(),
                _ => value.clone(),
            },
            Value::Bool(on) if shape.flag.len() == 2 => {
                shape.flag[usize::from(!on)].as_str().into()
            }
            Value::String(text) => {
                if let Some(word) = shape.native_words.get(text) {
                    return Some(word.as_str().into());
                }
                let found = match self.base.pointer(text).filter(|_| text.starts_with('/')) {
                    Some(found) if !found.is_object() && !found.is_array() => {
                        let steps: Vec<_> = text[1..].split('/').collect();
                        let device = self.schema.root_of("Device");
                        let is_secret = device.is_none_or(|device| {
                            self.schema.is_secret_at(&device, self.base, &steps)
                        });
                        if is_secret {
                            return None;
                        }
                        found
                    }
                    _ => value,
                };
                let before = shape.cut.as_deref().zip(found.as_str());
                match before.and_then(|(cut, text)| text.split_once(cut)) {
                    Some((before, _)) => before.into(),
                    None => found.clone(),
                }
            }
            value => value.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(objects: &Value) -> Deployed {
        let mut common = json!({"class": "Tenant"});
        let own = objects.as_object().unwrap().clone();
        common.as_object_mut().unwrap().extend(own);
        let device = json!({"class": "Device", "schemaVersion": "1.0.0", "Common": common});
        Schema::onboarding().deployed(&device)
    }

    fn shown(found: &Deployed) -> Vec<String> {
        let objects = found.objects.iter();
        let name = |name: &DeployedName| match name {
            DeployedName::Given { name, folder } => format!("/{folder}/{name}"),
            other => format!("{other:?}"),
        };
        let lines = objects.map(|one| {
            let fields = Value::Object(one.fields.clone());
            format!("{} {} {fields}", one.kind, name(&one.name))
        });
        lines.collect()
    }

    #[test]
    fn each_object_has_its_native_names_and_words() {
        let found = read(&json!({
            "internal": {"class": "VLAN", "tag": 10, "failsafeEnabled": true, "interfaces": [
                {"name": "1.1", "tagged": false}, {"name": "1.2"},
            ]},
            "exit": {"class": "Route", "gw": "192.0.2.1", "localOnly": true},
            "over": {"class": "Tunnel", "tunnelType": "vxlan", "port": 4789, "usePmtu": false},
            "limits": {"class": "SSHD", "maxAuthTries": 3, "allow": "all"},
        }));
        assert_eq!(
            shown(&found),
            [
                r#"net/route /LOCAL_ONLY/exit {"gw":"192.0.2.1"}"#,
                r#"net/vlan /Common/internal {"failsafe":"enabled","interfaces":[{"name":"1.1","tagged":false},{"name":"1.2"}],"tag":10}"#,
                r#"sys/sshd Only {"allow":"All"}"#,
                r#"net/tunnels/tunnel /Common/over {"use-pmtu":"disabled"}"#,
                r#"net/tunnels/vxlan /Common/over_vxlan {"port":4789}"#,
            ]
        );
        let place = |path: &str| {
            let mut all = found.properties.iter();
            let one = all.find(|one| one.path == path).unwrap();
            (one.object, one.field.join("/"), one.given)
        };
        let tagged = place("/Common/internal/interfaces/0/tagged");
        assert_eq!(tagged, (1, "interfaces/0/tagged".into(), Given::Value));
        let tries = place("/Common/limits/maxAuthTries");
        assert_eq!(tries, (2, "include".into(), Given::Packed));
        let [only] = &found.unmapped[..] else {
            panic!("{:?}", found.unmapped);
        };
        assert_eq!(
            (&*only.class, &*only.path),
            ("Route", "/Common/exit/localOnly")
        );
    }

    #[test]
    fn a_class_can_set_more_than_one_object() {
        let found = read(&json!({
            "remote": {"class": "Authentication", "enabledSourceType": "activeDirectory",
                "radius": {"servers": {
                    "primary": {"server": "192.0.2.1", "secret": "probe"},
                    "secondary": {"server": "192.0.2.2", "secret": "probe"},
                }},
            },
            "system": {"class": "System", "mcpAuditLog": "all", "cliInactivityTimeout": 60},
            "vars": {"class": "DbVariables", "ui.advisory.enabled": true},
            "ha": {"class": "FailoverUnicast", "address": "192.0.2.3", "port": 1026},
            "log": {"class": "SyslogRemoteServer", "host": "192.0.2.4"},
            "reader": {"class": "User", "userType": "regular", "partitionAccess": {
                "Common": {"role": "guest"}, "all-partitions": {"role": "guest"},
            }},
        }));
        assert_eq!(
            shown(&found),
            [
                r#"cm/device Device {"unicast-address":{"ip":"192.0.2.3","port":1026}}"#,
                r#"sys/syslog Only {"remote-servers":[{"host":"192.0.2.4","name":"log"}]}"#,
                r#"auth/user /Common/reader {"partition-access":[{"name":"Common","role":"guest"},{"name":"all-partitions","role":"guest"}]}"#,
                r#"auth/source Only {"type":"active-directory"}"#,
                r"auth/radius /Common/system-auth {}",
                r#"auth/radius-server /Common/system_auth_name1 {"server":"192.0.2.1"}"#,
                r#"auth/radius-server /Common/system_auth_name2 {"server":"192.0.2.2"}"#,
                r"sys/global-settings Only {}",
                r#"cli/global-settings Only {"idle-timeout":1}"#,
                r"sys/software/update Only {}",
                r#"sys/db /Common/config.auditing {"value":"all"}"#,
                r#"sys/db /Common/ui.advisory.enabled {"value":true}"#,
            ]
        );
        assert!(!format!("{found:?}").contains("probe"));
    }

    #[test]
    fn a_pointer_gives_the_value_that_it_names_and_never_a_secret() {
        let found = read(&json!({
            "own": {"class": "SelfIp", "address": "192.0.2.5/24", "vlan": "/Common/internal"},
            "sync": {"class": "ConfigSync", "configsyncIp": "/Common/own/address"},
            "public": {"class": "SnmpCommunity", "name": "fixture-secret"},
            "leak": {"class": "System", "guiSecurityBannerText": "/Common/public/name"},
        }));
        let fields = |kind: &str| {
            let mut all = found.objects.iter();
            &all.find(|one| one.kind == kind).unwrap().fields
        };
        assert_eq!(fields("cm/device")["configsync-ip"], "192.0.2.5");
        assert_eq!(fields("net/self")["vlan"], "/Common/internal");
        assert!(fields("sys/global-settings").is_empty());
        assert!(
            found
                .properties
                .iter()
                .any(|one| one.path == "/Common/hidden-1/name")
        );
        let community = &shown(&found)[4..5];
        assert_eq!(community, [r"sys/snmp/communities /Common/hidden-1 {}"]);
        assert!(!format!("{found:?}").contains("fixture-secret"));
    }
}

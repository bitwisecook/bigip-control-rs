// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The values that a device has now, beside those of a document.

use std::collections::{BTreeMap, BTreeSet};

use bigip_application::document::Given;
use bigip_call::secret;
use bigip_object::{FieldState, Kind, ObjectRef, Observation, Presence, View};
use bigip_planner::variables;
use serde_json::Value as Json;

use super::{DocumentProperty, DocumentView};
use crate::Read;

/// A native field that a document sets, with the value of now.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FieldChange {
    /// The properties of the document that set the field. It is empty for an
    /// entry that only the device has.
    pub paths: Vec<String>,
    /// The place of the object in [`DocumentView::objects`].
    pub object: usize,
    /// The object or the entry of it. `None` for an object without a key.
    pub key: Option<ObjectRef>,
    pub field: String,
    /// The value on the device. `None` for a secret, and for an object that is
    /// not there.
    pub now: Option<FieldState>,
    /// The value of the document. `None` for a secret, and for a value inside
    /// another text.
    pub after: Option<FieldState>,
    pub effect: Effect,
}

/// A document, and what it does to a device.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DocumentChanges {
    pub document: DocumentView,
    /// Each native field that the document sets.
    pub fields: Vec<FieldChange>,
}

/// What a document does to a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Effect {
    /// The device has the value already.
    Same,
    Change,
    /// The device does not have the object or the entry.
    Create,
    /// Only the device has this entry of a list that the document sets. The
    /// engine can remove it.
    Extra,
    /// The value is a secret, so nothing compares it.
    Secret,
    Unclear(Unclear),
}

/// Why the effect of a document on a field is not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unclear {
    /// The document does not give the name of the object.
    NoName,
    /// The device has the value inside another text, which is in `now`.
    Packed,
    /// The read of the device does not have the object or the field.
    NotRead,
    /// The library has no type for the field.
    NoType,
    /// The two values have different forms, so the text does not prove a change.
    Form,
}

/// An object or an entry on both sides. `None` when it is not there.
struct Pair<'v> {
    document: &'v Observation,
    device: Result<Option<&'v Observation>, Unclear>,
}

fn on_device<'v>(device: &'v View, key: &ObjectRef) -> Result<Option<&'v Observation>, Unclear> {
    match device.observation(key) {
        Some(found) => match found.presence {
            Presence::Present => Ok(Some(found)),
            Presence::Absent => Ok(None),
            Presence::Unknown(_) => Err(Unclear::NotRead),
        },
        None if device.is_complete(&key.kind) => Ok(None),
        None => Err(Unclear::NotRead),
    }
}

/// Whether the text of an opaque value names a secret at any depth.
fn has_secret(value: &Json) -> bool {
    match value {
        Json::Object(map) => map
            .iter()
            .any(|(name, value)| secret::can_be_secret(name) || has_secret(value)),
        Json::Array(values) => values.iter().any(has_secret),
        _ => false,
    }
}

fn is_secret(object: &Observation, field: &str, state: &FieldState) -> bool {
    let opaque = match state {
        FieldState::Opaque(text) => serde_json::from_str(text).unwrap_or_default(),
        _ => Json::Null,
    };
    variables::is_secret(object, field) || has_secret(&opaque)
}

/// Whether the device has each value that the document gives.
fn holds(device: &Json, document: &Json) -> bool {
    match (device, document) {
        (Json::Object(device), Json::Object(document)) => document
            .iter()
            .all(|(name, value)| device.get(name).is_some_and(|now| holds(now, value))),
        (Json::Array(device), Json::Array(document)) => {
            device.len() == document.len()
                && document
                    .iter()
                    .all(|value| device.iter().any(|now| holds(now, value)))
        }
        _ => device == document,
    }
}

fn effect(now: &FieldState, after: &FieldState) -> Effect {
    match (now, after) {
        (_, FieldState::Unread(_)) => Effect::Unclear(Unclear::NoType),
        (FieldState::Unread(_), _) => Effect::Unclear(Unclear::NotRead),
        _ if now.same_value(after) => Effect::Same,
        (FieldState::Opaque(now), FieldState::Opaque(after)) => {
            let read = |text: &str| {
                let value = serde_json::from_str::<Json>(text).ok();
                value.filter(|value| value.is_object() || value.is_array())
            };
            match (read(now), read(after)) {
                (Some(now), Some(after)) if holds(&now, &after) => Effect::Same,
                (None, None) if now == after => Effect::Same,
                (None, None) => Effect::Change,
                _ => Effect::Unclear(Unclear::Form),
            }
        }
        (FieldState::Opaque(_), _) | (FieldState::Known { .. }, FieldState::Opaque(_)) => {
            Effect::Unclear(Unclear::Form)
        }
        _ => Effect::Change,
    }
}

/// The settings that have the objects of a kind as entries. The name of an SNMP
/// community is a secret, so only a read of all the entries can find it.
fn owner(kind: &Kind) -> Option<ObjectRef> {
    let is_entry = kind.path().starts_with("sys/snmp/");
    is_entry.then(|| ObjectRef::new(Kind::new("sys/snmp"), ""))
}

/// Whether an object of the device does not have an entry. `block` is the field
/// of a nested block.
fn absent<'v>(
    object: &Observation,
    block: Option<&str>,
) -> Result<Option<&'v Observation>, Unclear> {
    match block {
        Some(field) if object.blocks.contains_key(field) => Ok(None),
        Some(field) if matches!(object.field(field), FieldState::Opaque(_)) => Err(Unclear::Form),
        None if object.provenance.complete => Ok(None),
        _ => Err(Unclear::NotRead),
    }
}

impl DocumentView {
    /// Whether the document sets fields of the device itself, and no caller gave
    /// its name.
    #[must_use]
    pub fn needs_device(&self) -> bool {
        let mut problems = self.objects.iter().filter_map(|one| one.key.as_ref().err());
        problems.any(|problem| problem.code == super::NO_DEVICE)
    }

    /// What to read from the device for [`Self::against`].
    #[must_use]
    pub fn read(&self) -> Read {
        let keys = self.objects.iter().filter_map(|one| one.key.as_ref().ok());
        // An entry can have a secret name, which must not be in a request.
        let names = keys.map(|key| owner(&key.kind).unwrap_or_else(|| key.clone()));
        Read::keys(names.collect::<BTreeSet<_>>())
    }

    /// The object of the device for one of the document.
    fn on_device<'v>(
        &self,
        device: &'v View,
        key: &ObjectRef,
    ) -> Result<Option<&'v Observation>, Unclear> {
        let own = self.secret_keys.get(key).unwrap_or(key);
        let Some(owner) = owner(&own.kind) else {
            return on_device(device, own);
        };
        let Some(owner) = on_device(device, &owner)? else {
            return Ok(None);
        };
        // A source can leave out the folder.
        let short = |key: &ObjectRef| {
            let name = key.name.as_deref().unwrap_or_default();
            let name = name.strip_prefix("/Common/").unwrap_or(name);
            name.trim_start_matches('/').to_owned()
        };
        let mut entries = owner.parts.values();
        match entries.find(|one| one.key.kind == own.kind && short(&one.key) == short(own)) {
            None => absent(owner, None),
            found => Ok(found),
        }
    }

    /// The document with the result of [`Self::against`].
    #[must_use]
    pub fn compared(self, device: &View) -> DocumentChanges {
        DocumentChanges {
            fields: self.against(device),
            document: self,
        }
    }

    /// Compares each field that the document sets with a view of the device.
    /// The order is that of the document, and the entries that only the device
    /// has come last.
    ///
    /// The engine can also change a field that the document does not give. Such a
    /// field is not here, so an empty result does not prove that nothing changes.
    #[must_use]
    pub fn against(&self, device: &View) -> Vec<FieldChange> {
        let mut changes: Vec<FieldChange> = vec![];
        let mut places = BTreeMap::new();
        for property in &self.properties {
            if property.is_name() || self.has_entries(property) {
                continue;
            }
            let field = property.own_field();
            let place = (property.object, property.part.clone(), field.to_owned());
            if let Some(at) = places.get(&place) {
                let change: &mut FieldChange = &mut changes[*at];
                change.paths.push(property.path.clone());
                continue;
            }
            places.insert(place, changes.len());
            changes.push(self.change(device, property, field));
        }
        changes.extend(self.extras(device));
        changes
    }

    /// Whether other properties are for the entries or the block in this one.
    fn has_entries(&self, property: &DocumentProperty) -> bool {
        let mut others = self.properties.iter();
        others.any(|one| property.is_above(one) && one.part.is_some() && one.part != property.part)
    }

    fn pair<'v>(&'v self, device: &'v View, key: &ObjectRef) -> Option<Pair<'v>> {
        let Some(parent) = &key.parent else {
            return Some(Pair {
                document: self.view.observation(key)?,
                device: self.on_device(device, key),
            });
        };
        let above = self.pair(device, parent)?;
        // The parent on the device can have a secret name, so only the entry counts.
        let own = |object: &'v Observation| {
            let blocks = object.blocks.values().flatten();
            let mut all = object.parts.values().chain(blocks);
            all.find(|one| one.key.kind == key.kind && one.key.name == key.name)
        };
        let list = above
            .document
            .blocks
            .iter()
            .find(|(_, blocks)| blocks.iter().any(|one| one.key.kind == key.kind));
        Some(Pair {
            document: own(above.document)?,
            device: match above.device {
                Ok(Some(object)) => match own(object) {
                    None => absent(object, list.map(|(name, _)| &**name)),
                    found => Ok(found),
                },
                other => other,
            },
        })
    }

    fn change(&self, device: &View, property: &DocumentProperty, field: &str) -> FieldChange {
        let object = &self.objects[property.object];
        let key = property.part.clone().or_else(|| object.key.clone().ok());
        let mut change = FieldChange {
            paths: vec![property.path.clone()],
            object: property.object,
            key: key.clone(),
            field: field.to_owned(),
            now: None,
            after: None,
            effect: Effect::Unclear(Unclear::NoName),
        };
        if property.given == Given::Secret {
            change.effect = Effect::Secret;
            return change;
        }
        let Some(pair) = key.and_then(|key| self.pair(device, &key)) else {
            return change;
        };
        let after = pair.document.field(field);
        let now = pair.device.map(|found| found.map(|one| one.field(field)));
        let seen = pair.device.ok().flatten();
        if is_secret(pair.document, field, &after)
            || seen.is_some_and(|one| is_secret(one, field, &one.field(field)))
        {
            change.effect = Effect::Secret;
            return change;
        }
        let is_packed = property.given == Given::Packed;
        change.effect = match &now {
            Err(why) => Effect::Unclear(*why),
            Ok(None) => Effect::Create,
            Ok(Some(_)) if is_packed => Effect::Unclear(Unclear::Packed),
            Ok(Some(now)) => effect(now, &after),
        };
        change.now = now.ok().flatten();
        change.after = (!is_packed).then_some(after);
        change
    }

    fn extras(&self, device: &View) -> Vec<FieldChange> {
        let mut lists = BTreeMap::new();
        for property in &self.properties {
            let mut part = property.part.as_ref();
            while let Some((key, parent)) = part.and_then(|key| Some((key, key.parent.as_deref()?)))
            {
                let place = (parent.clone(), key.kind.clone());
                lists
                    .entry(place)
                    .or_insert((property.object, &property.field));
                part = Some(parent);
            }
        }
        let mut extras = vec![];
        for ((parent, kind), (object, field)) in lists {
            let Some(pair) = self.pair(device, &parent) else {
                continue;
            };
            let entries = |one: &'_ Observation| {
                let blocks = one.blocks.iter();
                let blocks = blocks.flat_map(|(name, all)| {
                    all.iter()
                        .map(move |one| (Some(name.clone()), one.key.clone()))
                });
                let parts = one.parts.values().map(|one| (None, one.key.clone()));
                let all = parts.chain(blocks).filter(|(_, key)| key.kind == kind);
                all.collect::<Vec<_>>()
            };
            let own = entries(pair.document);
            let now = pair.device.ok().flatten().map_or_default(entries);
            for (list, key) in now {
                if !own.iter().any(|(_, one)| one.name == key.name) {
                    extras.push(FieldChange {
                        paths: vec![],
                        object,
                        key: Some(
                            parent
                                .clone()
                                .part(key.kind, key.name.as_deref().unwrap_or_default()),
                        ),
                        field: list.map_or_else(|| field.clone(), String::from),
                        now: None,
                        after: None,
                        effect: Effect::Extra,
                    });
                }
            }
        }
        extras
    }
}

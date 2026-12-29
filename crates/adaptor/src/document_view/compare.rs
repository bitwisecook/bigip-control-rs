// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The values that a device has now, beside those of a document.

use std::collections::BTreeMap;

use bigip_application::document::Given;
use bigip_call::secret;
use bigip_object::{FieldState, ObjectRef, Observation, Presence, View};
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
        let shown = self.objects.iter().filter(|one| !one.hidden);
        let mut names: Vec<_> = shown.filter_map(|one| one.key.clone().ok()).collect();
        names.sort();
        names.dedup();
        Read::keys(names)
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

    /// Whether other properties are for the entries of this list.
    fn has_entries(&self, property: &DocumentProperty) -> bool {
        let mut others = self.properties.iter();
        property.part.is_none()
            && others.any(|one| {
                one.object == property.object && one.field == property.field && one.part.is_some()
            })
    }

    fn pair<'v>(&'v self, device: &'v View, key: &ObjectRef) -> Option<Pair<'v>> {
        let Some(parent) = &key.parent else {
            return Some(Pair {
                document: self.view.observation(key)?,
                device: on_device(device, key),
            });
        };
        let above = self.pair(device, parent)?;
        let own = |object: &'v Observation| object.parts.values().find(|part| part.key == *key);
        Some(Pair {
            document: own(above.document)?,
            device: match above.device {
                Ok(Some(object)) => match own(object) {
                    None if !object.provenance.complete => Err(Unclear::NotRead),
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
        if property.given == Given::Secret || object.hidden {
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
            if let Some(part) = &property.part {
                let place = (property.object, part.kind.clone());
                lists.entry(place).or_insert(&property.field);
            }
        }
        let mut extras = vec![];
        for ((object, kind), field) in lists {
            let key = self.objects[object].key.as_ref().ok();
            let Some(pair) = key.and_then(|key| self.pair(device, key)) else {
                continue;
            };
            let entries = pair.device.ok().flatten().into_iter();
            for entry in entries.flat_map(|one| one.parts.values()) {
                let mut own = pair.document.parts.values();
                if entry.key.kind == kind && !own.any(|one| one.key == entry.key) {
                    extras.push(FieldChange {
                        paths: vec![],
                        object,
                        key: Some(entry.key.clone()),
                        field: field.clone(),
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

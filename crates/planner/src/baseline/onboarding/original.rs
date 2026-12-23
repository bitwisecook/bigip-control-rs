// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What a DO deployment does to objects that the document does not name.
//!
//! At its first deployment, DO records the configuration of the device. A
//! later document replaces a class as a whole. If it names one VLAN, DO deletes
//! each other VLAN in Common, also a recorded one. For a class that it does not
//! name, DO puts the record back, so an object that another tool made after the
//! record is removed (LAB-07).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use super::{Entry, Footprint};

/// The DO classes that the preview compares, with their native collections.
pub const COMPARED: [(&str, &str); 3] = [
    ("VLAN", "/mgmt/tm/net/vlan"),
    ("SelfIp", "/mgmt/tm/net/self"),
    ("Route", "/mgmt/tm/net/route"),
];

/// The names of the objects in Common, and the level of each module.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    /// The names for each class of [`COMPARED`].
    pub objects: BTreeMap<String, BTreeSet<String>>,
    /// The level of each module, such as `nominal`.
    pub modules: BTreeMap<String, String>,
}

/// The configuration that DO recorded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Record {
    /// DO has no record, so this deployment makes it from the device.
    Absent,
    /// The record.
    Known(Inventory),
    /// The record cannot be read.
    #[default]
    Unknown,
}

/// What DO puts back, and what it can delete.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Original {
    /// What DO recorded.
    pub record: Record,
    /// What the device has.
    pub current: Inventory,
}

/// A change by DO that the document does not name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SideEffect {
    /// The object is on the device. The document names others of its class, or
    /// the record does not have it.
    Remove {
        /// The DO class.
        class: String,
        /// The name in Common.
        name: String,
    },
    /// The object is in the record, and not on the device.
    Create {
        /// The DO class.
        class: String,
        /// The name in Common.
        name: String,
    },
    /// The module has another level than in the record.
    Module {
        /// The module, such as `pem`.
        module: String,
        /// The level on the device.
        from: String,
        /// The level in the record.
        to: String,
    },
}

impl fmt::Display for SideEffect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Remove { class, name } => write!(formatter, "remove {class} /Common/{name}"),
            Self::Create { class, name } => write!(formatter, "create {class} /Common/{name}"),
            Self::Module { module, from, to } => {
                write!(formatter, "change module {module} from {from} to {to}")
            }
        }
    }
}

impl Original {
    /// What DO can change outside the document. With an unknown record, only
    /// the classes that the document names are here.
    #[must_use]
    pub fn side_effects(&self, requested: &Footprint) -> Vec<SideEffect> {
        let record = match &self.record {
            Record::Known(record) => Some(record),
            Record::Absent | Record::Unknown => None,
        };
        let none = BTreeSet::new();
        let mut effects = vec![];
        for (class, _) in COMPARED {
            let names = |from: &Inventory| from.objects.get(class).unwrap_or(&none).clone();
            let now = names(&self.current);
            let in_document: BTreeSet<_> = requested
                .keys()
                .filter_map(|entry| match entry {
                    Entry::Object { name, class: of } if of == class => Some(name.clone()),
                    _ => None,
                })
                .collect();
            let kept = if in_document.is_empty() {
                record.map_or_else(|| now.clone(), names)
            } else {
                in_document.clone()
            };
            let change = |name: &String, remove| {
                let (class, name) = (class.to_owned(), name.clone());
                if remove {
                    SideEffect::Remove { class, name }
                } else {
                    SideEffect::Create { class, name }
                }
            };
            effects.extend(now.difference(&kept).map(|name| change(name, true)));
            if in_document.is_empty() {
                effects.extend(kept.difference(&now).map(|name| change(name, false)));
            }
        }
        let Some(record) = record else {
            return effects;
        };
        let provisioned: BTreeSet<_> = requested
            .iter()
            .filter(
                |(entry, _)| matches!(entry, Entry::Object { class, .. } if class == "Provision"),
            )
            .flat_map(|(_, modules)| modules)
            .collect();
        for (module, from) in &self.current.modules {
            let to = record.modules.get(module).map_or("none", String::as_str);
            if from != to && !provisioned.contains(module) {
                effects.push(SideEffect::Module {
                    module: module.clone(),
                    from: from.clone(),
                    to: to.into(),
                });
            }
        }
        effects
    }
}

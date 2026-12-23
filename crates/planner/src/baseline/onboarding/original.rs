// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What a DO deployment does to objects that the document does not name.
//!
//! At its first deployment, DO records the configuration of the device. At
//! each later one, it puts back what the document does not name. An object
//! that another tool made after the record is thus removed (LAB-07).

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

/// The configuration that DO puts back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Original {
    /// DO has no record, so this deployment makes it and puts nothing back.
    Unrecorded,
    /// The record, and the device now.
    Recorded {
        /// What DO recorded.
        original: Inventory,
        /// What the device has.
        current: Inventory,
    },
    /// The record cannot be read.
    #[default]
    Unknown,
}

/// A change by DO that the document does not name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SideEffect {
    /// The object is on the device, and not in the record.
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
    /// What DO can change outside the document, or `None` if that is unknown.
    #[must_use]
    pub fn side_effects(&self, requested: &Footprint) -> Option<Vec<SideEffect>> {
        let (original, current) = match self {
            Self::Unknown => return None,
            Self::Unrecorded => return Some(vec![]),
            Self::Recorded { original, current } => (original, current),
        };
        let in_document = |class: &str, name: &str| {
            requested.contains_key(&Entry::Object {
                name: name.into(),
                class: class.into(),
            })
        };
        let none = BTreeSet::new();
        let mut effects = vec![];
        for (class, _) in COMPARED {
            let names = |from: &Inventory| from.objects.get(class).unwrap_or(&none).clone();
            let (before, now) = (names(original), names(current));
            for name in before.symmetric_difference(&now) {
                if in_document(class, name) {
                    continue;
                }
                let (class, name) = (class.to_owned(), name.clone());
                effects.push(if now.contains(&name) {
                    SideEffect::Remove { class, name }
                } else {
                    SideEffect::Create { class, name }
                });
            }
        }
        let provisioned: BTreeSet<_> = requested
            .iter()
            .filter(
                |(entry, _)| matches!(entry, Entry::Object { class, .. } if class == "Provision"),
            )
            .flat_map(|(_, modules)| modules)
            .collect();
        for (module, from) in &current.modules {
            let to = original.modules.get(module).map_or("none", String::as_str);
            if from != to && !provisioned.contains(module) {
                effects.push(SideEffect::Module {
                    module: module.clone(),
                    from: from.clone(),
                    to: to.into(),
                });
            }
        }
        Some(effects)
    }
}

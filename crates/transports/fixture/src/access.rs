// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Access policies and their items, as the device keeps them: a change to an
//! item is stored, and the profile shows "Required" until its next apply.

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// The access objects of the device.
#[derive(Debug, Default)]
pub struct Objects {
    /// The access policy of each profile, by full name.
    pub profiles: BTreeMap<String, String>,
    /// The items of each access policy, by full name.
    pub policies: BTreeMap<String, Vec<String>>,
    /// The caption of each policy item, by full name.
    pub items: BTreeMap<String, String>,
    /// The profiles with stored changes that are not in effect.
    pub unapplied: std::collections::BTreeSet<String>,
}

fn split(full: &str) -> (&str, &str) {
    let rest = full.trim_start_matches('/');
    rest.split_once('/').unwrap_or(("Common", rest))
}

impl Objects {
    /// The profiles whose policy holds the item.
    #[must_use]
    pub fn owners(&self, item: &str) -> Vec<String> {
        self.profiles
            .iter()
            .filter(|(_, policy)| {
                self.policies
                    .get(*policy)
                    .is_some_and(|items| items.iter().any(|i| i == item))
            })
            .map(|(profile, _)| profile.clone())
            .collect()
    }

    /// The REST form of an access policy.
    #[must_use]
    pub fn policy_json(&self, name: &str, generation: u64) -> Option<Value> {
        let items = self.policies.get(name)?;
        let (partition, short) = split(name);
        let links: Vec<Value> = items
            .iter()
            .map(|item| {
                let (p, n) = split(item);
                json!({"name": n, "partition": p, "priority": 0})
            })
            .collect();
        Some(json!({
            "kind": "tm:apm:policy:access-policy:access-policystate",
            "name": short, "partition": partition, "fullPath": name,
            "generation": generation,
            "items": links,
            "startItem": items.first(),
            "defaultEnding": items.last(),
        }))
    }

    /// The REST form of a policy item.
    #[must_use]
    pub fn item_json(&self, name: &str, generation: u64) -> Option<Value> {
        let caption = self.items.get(name)?;
        let (partition, short) = split(name);
        Some(json!({
            "kind": "tm:apm:policy:policy-item:policy-itemstate",
            "name": short, "partition": partition, "fullPath": name,
            "generation": generation,
            "caption": caption, "color": 1, "itemType": "action",
        }))
    }

    /// The statistics of a profile: its marker.
    #[must_use]
    pub fn stats_json(&self, name: &str) -> Value {
        let marker = if self.unapplied.contains(name) {
            "Required"
        } else {
            "Not-Required"
        };
        json!({"entries": {format!("https://localhost/mgmt/tm/apm/profile/access/{}/stats", name.replace('/', "~")): {
            "nestedStats": {"entries": {"configSyncState": {"description": marker}}}
        }}})
    }

    /// Stores a change of the caption of an item: each owner then needs an
    /// apply.
    pub fn set_caption(&mut self, item: &str, caption: &str) -> bool {
        let Some(stored) = self.items.get_mut(item) else {
            return false;
        };
        caption.clone_into(stored);
        for owner in self.owners(item) {
            self.unapplied.insert(owner);
        }
        true
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Access policies and their items, as the device keeps them: a change to an
//! item is stored, and the profile shows "Required" until its next apply.

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// The access objects of the device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Objects {
    /// The access policy of each profile, by full name.
    pub profiles: BTreeMap<String, String>,
    /// The items of each access policy, by full name.
    pub policies: BTreeMap<String, Vec<String>>,
    /// The caption of each policy item, by full name.
    pub items: BTreeMap<String, String>,
    /// The profiles with stored changes that are not in effect.
    pub unapplied: std::collections::BTreeSet<String>,
    /// The profiles whose customization holds content of its own.
    pub customized: std::collections::BTreeSet<String>,
    /// The agents, by full name.
    pub agents: std::collections::BTreeSet<String>,
}

/// The checksum of a customization group that holds no content of its own.
pub const DEFAULT_CUSTOMIZATION: &str = "SHA1:62:fd61541c1097d460e42c50904684def2794ba70d";

/// The link of an object, as the device gives it.
#[must_use]
pub fn link(collection: &str, full: &str) -> Value {
    json!({"link": format!("https://localhost/mgmt/tm/{collection}/{}?ver=21.1.0.4", full.replace('/', "~"))})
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
                json!({"name": n, "partition": p, "priority": 0,
                       "nameReference": link("apm/policy/policy-item", item)})
            })
            .collect();
        Some(json!({
            "kind": "tm:apm:policy:access-policy:access-policystate",
            "name": short, "partition": partition, "fullPath": name,
            "generation": generation,
            "items": links,
            "startItem": items.first(),
            "startItemReference": items.first().map(|i| link("apm/policy/policy-item", i)),
            "defaultEnding": items.last(),
            "defaultEndingReference": items.last().map(|i| link("apm/policy/policy-item", i)),
        }))
    }

    /// The REST form of the general customization group of a profile.
    #[must_use]
    pub fn customization_json(&self, name: &str, generation: u64) -> Option<Value> {
        let profile = name.strip_suffix("_general_ui")?;
        if !self.profiles.contains_key(profile) {
            return None;
        }
        let (partition, short) = split(name);
        let checksum = if self.customized.contains(profile) {
            "SHA1:4096:0123456789abcdef0123456789abcdef01234567"
        } else {
            DEFAULT_CUSTOMIZATION
        };
        Some(json!({
            "kind": "tm:apm:policy:customization-group:customization-groupstate",
            "name": short, "partition": partition, "fullPath": name,
            "generation": generation, "type": "general-ui", "checksum": checksum,
        }))
    }

    /// Makes an object of a collection, as a POST does. The device refuses
    /// a name that exists.
    ///
    /// # Errors
    /// The status and text of the refusal.
    pub fn create(&mut self, collection: &str, body: &Value) -> Result<String, (u16, String)> {
        let partition = body["partition"].as_str().unwrap_or("Common");
        let full = format!("/{partition}/{}", body["name"].as_str().unwrap_or_default());
        let exists = |found: bool| {
            if found {
                Err((
                    409,
                    format!("01020066:3: The requested object ({full}) already exists."),
                ))
            } else {
                Ok(())
            }
        };
        let full_of = |entry: &Value| {
            let p = entry["partition"].as_str().unwrap_or(partition);
            format!("/{p}/{}", entry["name"].as_str().unwrap_or_default())
        };
        match collection {
            "/mgmt/tm/apm/policy/policy-item" => {
                exists(self.items.contains_key(&full))?;
                let caption = body["caption"].as_str().unwrap_or_default();
                self.items.insert(full.clone(), caption.into());
            }
            "/mgmt/tm/apm/policy/access-policy" => {
                exists(self.policies.contains_key(&full))?;
                let items = body["items"].as_array().into_iter().flatten().map(full_of);
                self.policies.insert(full.clone(), items.collect());
            }
            "/mgmt/tm/apm/profile/access" => {
                exists(self.profiles.contains_key(&full))?;
                let policy = body["accessPolicy"].as_str().unwrap_or_default();
                self.profiles.insert(full.clone(), policy.into());
            }
            c if c.starts_with("/mgmt/tm/apm/policy/agent/") => {
                exists(!self.agents.insert(full.clone()))?;
            }
            _ => return Err((400, format!("unsupported POST {collection}"))),
        }
        Ok(full)
    }

    /// Deletes the object of a REST path. The device makes and removes the
    /// customization groups of a profile, so their delete always answers.
    ///
    /// # Errors
    /// 404 for an object that is not there.
    pub fn delete(&mut self, route: &str) -> Result<(), (u16, String)> {
        let (collection, name) = route.rsplit_once('/').unwrap_or((route, ""));
        let full = name.replace('~', "/");
        let found = match collection {
            "/mgmt/tm/apm/policy/policy-item" => self.items.remove(&full).is_some(),
            "/mgmt/tm/apm/policy/access-policy" => self.policies.remove(&full).is_some(),
            "/mgmt/tm/apm/profile/access" => self.profiles.remove(&full).is_some(),
            "/mgmt/tm/apm/policy/customization-group" => true,
            c if c.starts_with("/mgmt/tm/apm/policy/agent/") => self.agents.remove(&full),
            _ => return Err((400, format!("unsupported DELETE {route}"))),
        };
        if found {
            Ok(())
        } else {
            Err((
                404,
                format!("01020036:3: The requested object ({full}) was not found."),
            ))
        }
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The stage of a copy of an access profile through REST: every object that
//! the references of the profile reach in its partition, renamed for the
//! generation and made in one REST transaction. The device makes the
//! customization groups of the copy; a group with content of its own stops
//! the stage, as the copy cannot keep it.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_rest::is_absent;
use bigip_transport::HttpExchange;
use serde_json::{Value as Json, json};

use super::RestCodec;
use crate::copy::access::{DEFAULT_CUSTOMIZATION, PROFILES, Renames, rename_json};
use crate::port::{Evidence, Outcome, Proof, Receipt, Recorder, Step, Unit, epoch_now, next_check};

/// The collection of customization groups.
const CUSTOMIZATION: &str = "/mgmt/tm/apm/policy/customization-group/";

/// Fields that the device sets, or that the copy must not take from the
/// source: the device makes the customization groups of the copy.
const DROPPED: &[&str] = &[
    "kind",
    "selfLink",
    "generation",
    "fullPath",
    "tmGeneration",
    "generationAction",
    "customizationKey",
    "modifiedSinceLastPolicySync",
    "customizationGroup",
    "epsGroup",
    "errormapGroup",
    "frameworkInstallationGroup",
    "generalUiGroup",
];

/// Whether the body of a create gives the object this full path.
fn names(body: &Json, full: &str) -> bool {
    let name = body["name"].as_str().unwrap_or_default();
    name == full
        || body["partition"]
            .as_str()
            .is_some_and(|partition| full == format!("/{partition}/{name}"))
}

fn in_doubt(receipt: Option<&Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        receipt: receipt.cloned(),
        next_check: next_check(),
        cause,
    }
}

impl<E: HttpExchange> RestCodec<E> {
    /// Stages the copy that the unit names. A copy that exists is the stage
    /// done, so a stage is idempotent.
    pub(super) fn stage_access_copy(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_sent = |cause: Problem| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause: cause.operation("adaptor.stage"),
        };
        let Some(Step::Rest { body, .. }) = unit.steps.first() else {
            return not_sent(Problem::new(
                Class::Invalid,
                "bigip.units.step",
                "a copy names its source",
            ));
        };
        let source = body["source"].as_str().unwrap_or_default().to_owned();
        let copy = body["fullPath"].as_str().unwrap_or_default().to_owned();
        match self.profile_exists(call, &copy) {
            Ok(true) => return committed(attempt),
            Ok(false) => {}
            Err(cause) => return not_sent(cause),
        }
        let objects = match self.closure(call, &source) {
            Ok(objects) => objects,
            Err(cause) => return not_sent(cause),
        };
        if let Some(group) = objects
            .iter()
            .filter(|(path, _)| path.starts_with(CUSTOMIZATION))
            .find(|(_, group)| group["checksum"].as_str() != Some(DEFAULT_CUSTOMIZATION))
        {
            return not_sent(
                Problem::new(
                    Class::Unsupported,
                    "bigip.copy.customized",
                    format!(
                        "the customization group {} of {source} has content of its own, which a copy cannot keep; change the profile in place",
                        group.1["fullPath"].as_str().unwrap_or_default()
                    ),
                )
                .delivered(Delivery::NotSent),
            );
        }
        let suffix = copy
            .strip_prefix(crate::copy::logical_name(&source))
            .unwrap_or_default();
        let renames: Renames = objects
            .iter()
            .filter(|(path, _)| !path.starts_with(CUSTOMIZATION))
            .filter_map(|(_, object)| object["fullPath"].as_str())
            .map(|full| {
                let new = format!("{}{suffix}", crate::copy::logical_name(full));
                (full.to_owned(), new)
            })
            .collect();
        let steps = creates(&objects, &renames);
        let transaction = match self.queue_steps(call, &steps) {
            Ok(transaction) => transaction,
            Err(cause) => return not_sent(cause),
        };
        let receipt = Receipt::Rest {
            transaction,
            queue: vec![],
            commit_sent: true,
            at: Some(epoch_now()),
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            let _ = self.driver.discard(call, transaction);
            return not_sent(cause);
        }
        match self
            .commit_steps(call, transaction)
            .map_err(crate::port::commit_error)
        {
            Ok(()) => self.access_copy_outcome(call, &copy, attempt),
            Err(cause) if cause.delivery == Delivery::NotSent => not_sent(cause),
            Err(cause) if cause.delivery == Delivery::Answered => Outcome::Refused {
                step: None,
                problem: cause,
            },
            Err(cause) => in_doubt(Some(&receipt), cause),
        }
    }

    /// Settles a stage whose commit has no known result. It never sends the
    /// commit again. A copy that is absent is proof only when its transaction
    /// has ended, or can no longer commit.
    pub(super) fn resolve_access_copy(
        &self,
        call: &Call,
        copy: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(&Receipt::Rest {
            transaction,
            commit_sent: true,
            at,
            ..
        }) = receipt
        else {
            return self.access_copy_outcome(call, copy, attempt);
        };
        match self.driver.transaction(call, transaction) {
            Ok(state) if matches!(state.state.as_str(), "COMPLETED" | "FAILED") => {}
            Ok(state) if matches!(state.state.as_str(), "STARTED" | "UPDATING") => {
                let ours = self
                    .driver
                    .commands(call, transaction)
                    .map(|commands| commands.iter().any(|command| names(&command["body"], copy)));
                match ours {
                    Ok(true) => {}
                    Ok(false) => return in_doubt(receipt, crate::port::possibly_delivered()),
                    Err(cause) => return in_doubt(receipt, cause),
                }
                match self.driver.discard(call, transaction) {
                    Ok(()) => {}
                    Err(cause) => return in_doubt(receipt, cause),
                }
            }
            Err(problem) if is_absent(&problem) => {
                if !crate::port::expired(at) {
                    return match self.access_copy_outcome(call, copy, attempt) {
                        Outcome::NotCommitted { .. } => {
                            in_doubt(receipt, crate::port::possibly_delivered())
                        }
                        outcome => outcome,
                    };
                }
            }
            Ok(_) => return in_doubt(receipt, crate::port::possibly_delivered()),
            Err(cause) => return in_doubt(receipt, cause),
        }
        self.access_copy_outcome(call, copy, attempt)
    }

    /// The outcome of a stage: the transaction made every object or none,
    /// so the copy of the profile shows it.
    pub(super) fn access_copy_outcome(&self, call: &Call, copy: &str, attempt: &str) -> Outcome {
        match self.profile_exists(call, copy) {
            Ok(true) => committed(attempt),
            Ok(false) => Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: Problem::new(
                    Class::Refused,
                    "bigip.copy.absent",
                    format!("{copy} does not exist"),
                ),
            },
            Err(cause) => Outcome::InDoubt {
                receipt: None,
                next_check: next_check(),
                cause,
            },
        }
    }

    /// Removes a staged copy: the profile, its access policy, and each
    /// object that their references reach with the suffix of the copy,
    /// users first. A source has no suffix, and is never removed.
    pub(super) fn remove_access_copy(&self, call: &Call, copy: &str) -> Result<(), Problem> {
        let suffix = copy
            .strip_prefix(crate::copy::logical_name(copy))
            .unwrap_or_default();
        if suffix.is_empty() {
            return Ok(());
        }
        let objects = match self.closure(call, copy) {
            Ok(objects) => objects,
            Err(problem) if is_absent(&problem) => return Ok(()),
            Err(problem) => return Err(problem),
        };
        let rank = |path: &str| {
            [
                PROFILES,
                "/apm/policy/access-policy/",
                "/apm/policy/policy-item/",
                "/apm/policy/agent/",
            ]
            .iter()
            .position(|c| path.contains(c))
            .unwrap_or(4)
        };
        let mut paths: Vec<&String> = objects.keys().filter(|p| p.contains(suffix)).collect();
        paths.sort_by_key(|p| rank(p));
        for path in paths {
            let request = bigip_transport::HttpRequest::new("DELETE", path.clone());
            match self
                .driver
                .send(call, &request, bigip_call::RetryClass::Idempotent)
            {
                Err(problem) if !is_absent(&problem) => return Err(problem),
                _ => {}
            }
        }
        Ok(())
    }

    /// Removes each copy of a logical access profile that `keep` does not
    /// name. The device refuses to delete a profile that a virtual server
    /// uses.
    pub(super) fn remove_old_access_copies(
        &self,
        call: &Call,
        logical: &str,
        keep: &[String],
    ) -> Result<(), Problem> {
        let listed = self
            .driver
            .get(call, &format!("{PROFILES}?%24select=fullPath"))?;
        for name in crate::copy::old_copies(&listed, logical, keep) {
            self.remove_access_copy(call, &name)?;
        }
        Ok(())
    }

    fn profile_exists(&self, call: &Call, profile: &str) -> Result<bool, Problem> {
        let path = format!("{PROFILES}/{}", bigip_driver_rest::rest_name(profile));
        match self.driver.get(call, &path) {
            Ok(_) => Ok(true),
            Err(problem) if is_absent(&problem) => Ok(false),
            Err(problem) => Err(problem),
        }
    }

    /// Every object that the references of the profile reach in its
    /// partition, by REST path.
    fn closure(&self, call: &Call, profile: &str) -> Result<BTreeMap<String, Json>, Problem> {
        let partition = profile
            .trim_start_matches('/')
            .split_once('/')
            .map_or("Common", |(p, _)| p);
        let mut objects = BTreeMap::new();
        let mut next = vec![format!(
            "{PROFILES}/{}",
            bigip_driver_rest::rest_name(profile)
        )];
        while let Some(path) = next.pop() {
            if objects.contains_key(&path) {
                continue;
            }
            let object = self.driver.get(call, &path)?;
            let mut links = BTreeSet::new();
            references(&object, &mut links);
            next.extend(
                links
                    .into_iter()
                    .filter(|l| l.contains(&format!("/~{partition}~")))
                    .filter(|l| !objects.contains_key(l)),
            );
            objects.insert(path, object);
        }
        Ok(objects)
    }
}

/// The REST path of each reference to an access object in a reply, not to
/// a subcollection.
fn references(value: &Json, out: &mut BTreeSet<String>) {
    match value {
        Json::Object(map) => {
            for (key, value) in map {
                if key.ends_with("Reference") {
                    for link in value
                        .as_array()
                        .map_or_else(|| vec![value], |a| a.iter().collect())
                    {
                        if link["isSubcollection"] == true {
                            continue;
                        }
                        let path = link["link"]
                            .as_str()
                            .and_then(|l| l.split_once("/mgmt/tm/"))
                            .map(|(_, rest)| {
                                format!("/mgmt/tm/{}", rest.split('?').next().unwrap_or(rest))
                            });
                        if let Some(path) = path.filter(|p| p.starts_with("/mgmt/tm/apm/")) {
                            out.insert(path);
                        }
                    }
                } else {
                    references(value, out);
                }
            }
        }
        Json::Array(items) => items.iter().for_each(|i| references(i, out)),
        _ => {}
    }
}

/// The creates of the copy, each object after those it names: agents, then
/// items in the order of their rules, then access policies, then profiles.
fn creates(objects: &BTreeMap<String, Json>, renames: &Renames) -> Vec<Step> {
    let rank = |path: &str| {
        if path.starts_with("/mgmt/tm/apm/policy/agent/") {
            0
        } else if path.starts_with("/mgmt/tm/apm/policy/policy-item/") {
            1
        } else if path.starts_with("/mgmt/tm/apm/policy/access-policy/") {
            2
        } else if path.starts_with(PROFILES) {
            3
        } else {
            0
        }
    };
    let mut todo: Vec<(&String, &Json)> = objects
        .iter()
        .filter(|(path, _)| !path.starts_with(CUSTOMIZATION))
        .collect();
    todo.sort_by_key(|(path, _)| rank(path));
    // An item goes after the items that its rules name.
    let mut done: BTreeSet<&str> = BTreeSet::new();
    let mut ordered = Vec::new();
    while !todo.is_empty() {
        let ready = todo.iter().position(|(path, object)| {
            rank(path) != 1
                || object["rules"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .all(|rule| {
                        rule["nextItem"]
                            .as_str()
                            .is_none_or(|next| !renames.contains_key(next) || done.contains(next))
                    })
        });
        let (path, object) = todo.remove(ready.unwrap_or(0));
        done.insert(object["fullPath"].as_str().unwrap_or_default());
        ordered.push((path, object));
    }
    ordered
        .into_iter()
        .map(|(path, object)| {
            let collection = path.rsplit_once('/').map_or(path.as_str(), |(c, _)| c);
            Step::Rest {
                method: "POST".into(),
                path: collection.into(),
                body: copy_body(object, renames),
            }
        })
        .collect()
}

/// The body that makes the copy of an object.
fn copy_body(object: &Json, renames: &Renames) -> Json {
    let mut body = object.clone();
    strip(&mut body);
    rename_json(&mut body, renames);
    if let Some(new) = object["fullPath"].as_str().and_then(|f| renames.get(f)) {
        body["name"] = json!(new.rsplit('/').next().unwrap_or(new));
    }
    body
}

/// Removes the fields that the device sets and every reference link.
fn strip(value: &mut Json) {
    match value {
        Json::Object(map) => {
            map.retain(|key, _| !key.ends_with("Reference") && !DROPPED.contains(&key.as_str()));
            map.values_mut().for_each(strip);
        }
        Json::Array(items) => items.iter_mut().for_each(strip),
        _ => {}
    }
}

fn committed(attempt: &str) -> Outcome {
    Outcome::Committed {
        attempt: attempt.into(),
        readback: Evidence {
            revision: None,
            digest: None,
            drift: vec![],
            clear: vec![],
            audit: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_creates_name_the_copy_and_come_after_what_they_name() {
        let objects: BTreeMap<String, Json> = [
            (
                "/mgmt/tm/apm/profile/access/~P~ap",
                json!({"fullPath": "/P/ap", "name": "ap", "partition": "P", "accessPolicy": "/P/ap",
                       "accessPolicyReference": {"link": "x"}, "tmGeneration": 3, "generalUiGroup": "/P/ap_general_ui"}),
            ),
            (
                "/mgmt/tm/apm/policy/access-policy/~P~ap",
                json!({"fullPath": "/P/ap", "name": "ap", "partition": "P", "startItem": "/P/ent",
                       "items": [{"name": "ent", "partition": "P", "nameReference": {"link": "y"}}, {"name": "end", "partition": "P"}]}),
            ),
            (
                "/mgmt/tm/apm/policy/policy-item/~P~ent",
                json!({"fullPath": "/P/ent", "name": "ent", "partition": "P", "rules": [{"nextItem": "/P/end"}]}),
            ),
            (
                "/mgmt/tm/apm/policy/policy-item/~P~end",
                json!({"fullPath": "/P/end", "name": "end", "partition": "P", "agents": [{"name": "end_ag", "partition": "P", "type": "ending-allow"}]}),
            ),
            (
                "/mgmt/tm/apm/policy/agent/ending-allow/~P~end_ag",
                json!({"fullPath": "/P/end_ag", "name": "end_ag", "partition": "P"}),
            ),
        ]
        .into_iter()
        .map(|(p, j)| (p.to_owned(), j))
        .collect();
        let renames: Renames = ["/P/ap", "/P/ent", "/P/end", "/P/end_ag"]
            .into_iter()
            .map(|f| (f.to_owned(), format!("{f}_g1")))
            .collect();
        let steps = creates(&objects, &renames);
        let bodies: Vec<(&str, &Json)> = steps
            .iter()
            .map(|s| match s {
                Step::Rest { path, body, .. } => (path.as_str(), body),
                _ => unreachable!(),
            })
            .collect();
        let order: Vec<&str> = bodies
            .iter()
            .map(|(_, b)| b["name"].as_str().unwrap())
            .collect();
        assert_eq!(order, ["end_ag_g1", "end_g1", "ent_g1", "ap_g1", "ap_g1"]);
        assert_eq!(bodies[0].0, "/mgmt/tm/apm/policy/agent/ending-allow");
        assert_eq!(bodies[1].1["agents"][0]["name"], "end_ag_g1");
        assert_eq!(bodies[2].1["rules"][0]["nextItem"], "/P/end_g1");
        assert_eq!(bodies[3].1["startItem"], "/P/ent_g1");
        assert_eq!(
            bodies[3].1["items"][0],
            json!({"name": "ent_g1", "partition": "P"})
        );
        let profile = bodies[4].1;
        assert_eq!(profile["accessPolicy"], "/P/ap_g1");
        for gone in [
            "tmGeneration",
            "generalUiGroup",
            "accessPolicyReference",
            "fullPath",
        ] {
            assert!(profile.get(gone).is_none(), "{gone}");
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Whether a new plan is the reviewed one, after a try of the same change. That
//! try leaves new revisions, such as of an LTM policy that got a draft, and these
//! change the name of a staged copy too. The settings stay the same.

use std::collections::BTreeMap;

use bigip_object::Observation;
use bigip_planner::Edit;
use sha2::{Digest, Sha256};

use crate::View;
use crate::port::Unit;

/// The digest of the settings of each object that a plan reads and changes. It
/// leaves out the revision and each field that only the device sets.
#[must_use]
pub fn settings(view: &View, units: &[Unit], edits: &[Edit]) -> BTreeMap<String, String> {
    units
        .iter()
        .flat_map(Unit::each)
        .map(|unit| &unit.key)
        .chain(edits.iter().map(Edit::read_key))
        .map(bigip_planner::root)
        .filter_map(|key| {
            let mut hash = Sha256::new();
            feed(&mut hash, view.observation(key)?);
            Some((key.to_string(), hex::encode(hash.finalize())))
        })
        .collect()
}

fn feed(hash: &mut Sha256, object: &Observation) {
    let kind = &object.key.kind;
    hash.update(format!("{}\n{:?}\n", object.key, object.presence));
    let known = crate::schema().get(kind);
    for (name, state) in &object.fields {
        let by_device = known
            .and_then(|known| known.get(name))
            .is_some_and(|field| field.device);
        if !by_device
            && !bigip_planner::parts::is_reported(kind, name, state)
            && !crate::port::is_monitor_result(kind, name, state)
        {
            hash.update(format!("{name}={state:?}\n"));
        }
    }
    let parts = object.parts.values();
    for part in parts.filter(|part| !bigip_planner::parts::is_made(part)) {
        feed(hash, part);
    }
}

/// The objects whose settings are not the same, or that only one plan has.
#[must_use]
pub fn changed(before: &BTreeMap<String, String>, now: &BTreeMap<String, String>) -> Vec<String> {
    let mut keys: Vec<_> = before.keys().chain(now.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|key| before.get(*key) != now.get(*key))
        .cloned()
        .collect()
}

/// Whether a new plan does what is left of the reviewed one, apart from the revisions
/// and the names of the copies that they stage. `done` has the units that the first
/// try committed: a change in place is there already, so the new plan can leave it out.
#[must_use]
pub fn is_rest(fresh: &[Unit], reviewed: &[Unit], done: &[Unit]) -> bool {
    let done = plain(done);
    let mut fresh = plain(fresh).into_iter().peekable();
    let is_left = |unit: &String| fresh.next_if_eq(unit).is_some() || done.contains(unit);
    plain(reviewed).iter().all(is_left) && fresh.next().is_none()
}

fn plain(units: &[Unit]) -> Vec<String> {
    fn clear(unit: &mut Unit) {
        unit.baseline = None;
        unit.baseline_digest.clear();
        unit.fence.clear();
        unit.joined.iter_mut().for_each(clear);
    }
    let copies: Vec<_> = units.iter().filter_map(crate::copy::staged).collect();
    let text = |unit: &Unit| {
        let mut unit = unit.clone();
        clear(&mut unit);
        let mut text = unit.to_json().to_string();
        for (_, copy) in &copies {
            let name = copy.name.as_deref().unwrap_or_default();
            let suffix = name.strip_prefix(crate::copy::logical_name(name));
            if let Some(suffix) = suffix.filter(|suffix| !suffix.is_empty()) {
                text = text.replace(suffix, "_g");
            }
        }
        text
    };
    units.iter().map(text).collect()
}

#[cfg(test)]
mod tests {
    use bigip_object::{ObjectRef, Value};

    use super::*;

    #[test]
    fn the_name_of_a_copy_and_a_revision_do_not_change_a_plan() {
        let plan = |source: &str, digest: &str, revision, previous: &str| {
            let waf = |name: &str| ObjectRef::new("asm/policy", name);
            let copy = crate::copy::copy_name(source, digest);
            let mut unit = crate::copy::waf_copy_unit(&waf(source), &waf(&copy));
            unit.baseline = Some(revision);
            vec![
                unit,
                crate::copy::generation_unit(&waf(source), &copy, previous, false),
            ]
        };
        let old = plan("/P/waf", &"a".repeat(12), 3, "/P/waf");
        let new = plan("/P/waf", &"b".repeat(12), 4, "/P/waf");
        assert!(is_rest(&new, &old, &[]));
        let other = plan("/P/waf", &"b".repeat(12), 4, "/P/x");
        assert!(!is_rest(&other, &old, &[]));
        assert!(!is_rest(&old[..1], &old, &[]) && !is_rest(&old, &old[..1], &[]));
        let place = ObjectRef::new("apm/policy/policy-item", "/P/i");
        let stored = Unit {
            route: "route:other:1".into(),
            ..crate::copy::waf_copy_unit(&place, &place)
        };
        let all = [std::slice::from_ref(&stored), &old].concat();
        assert!(is_rest(&new, &all, &[stored]));
        assert!(!is_rest(&new, &all, &[]));
    }

    #[test]
    fn a_setting_is_compared_and_a_report_of_the_device_is_not() {
        let key = ObjectRef::new("ltm/policy", "/P/lp");
        let digest = |fields: &[(&str, &str)], revision| {
            let provenance = bigip_object::Provenance {
                source: "rest".into(),
                revision: Some(revision),
                complete: true,
            };
            let mut object = Observation::present("a", key.clone(), provenance);
            for (name, text) in fields {
                let state = bigip_object::FieldState::Known {
                    value: Value::Text((*text).into()),
                    origin: bigip_object::Origin::Explicit,
                };
                object.fields.insert((*name).into(), state);
            }
            let mut hash = Sha256::new();
            feed(&mut hash, &object);
            hash.finalize()
        };
        let before = digest(&[("strategy", "first"), ("last-modified", "1")], 1);
        assert_eq!(
            before,
            digest(&[("strategy", "first"), ("last-modified", "2")], 2)
        );
        assert_ne!(
            before,
            digest(&[("strategy", "all"), ("last-modified", "1")], 1)
        );
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A host-owned service gate. None of these inputs are in the SDK run state.

use bigip_orchestrator::estate::frontend::{Join, JoinState};

use super::{
    BTreeMap, BTreeSet, ListenerKind, Time, Value,
    frontend::{membership, readings, routed},
};
use crate::digest;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Check {
    Public,
    Assets,
    Redirect,
    Cache,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Probe {
    intended_site: &'static str,
    served_site: &'static str,
    host: &'static str,
    request_generation: u64,
    valid_until: Time,
    status: u16,
}

/// The host can load this record on restart without modifying SDK work.
#[derive(Clone, Debug, Default)]
struct Gate {
    probes: BTreeMap<(&'static str, Check), Probe>,
}

impl Gate {
    fn current(&self, site: &'static str, check: Check, generation: u64, now: Time) -> bool {
        let (hostname, status) = match check {
            Check::Public | Check::Assets => ("shop.example.com", 200),
            Check::Redirect => ("shop.example.com", 308),
            Check::Cache => ("cache.shop.internal", 200),
        };
        self.probes.get(&(site, check)).is_some_and(|probe| {
            probe.request_generation == generation
                && probe.intended_site == site
                && probe.served_site == site
                && probe.host == hostname
                && probe.valid_until > now
                && probe.status == status
        })
    }

    fn offer(
        &self,
        eligible: &BTreeSet<&'static str>,
        common: bool,
        now: Time,
    ) -> BTreeSet<&'static str> {
        let verified = |site| {
            [Check::Public, Check::Redirect, Check::Assets]
                .into_iter()
                .all(|check| self.current(site, check, 19, now))
        };
        let both = ["east", "west"].into_iter().all(verified);
        eligible
            .iter()
            .copied()
            .filter(|site| if common { both } else { verified(site) })
            .collect()
    }
}

fn evidence(bits: &str) -> Gate {
    let mut gate = Gate::default();
    for (site, bit) in ["east", "west"].into_iter().zip(bits.bytes()) {
        let sample = Probe {
            intended_site: site,
            served_site: site,
            host: "shop.example.com",
            request_generation: 19,
            valid_until: Time(20),
            status: 200,
        };
        gate.probes.insert((site, Check::Public), sample.clone());
        gate.probes.insert(
            (site, Check::Redirect),
            Probe {
                status: 308,
                ..sample.clone()
            },
        );
        gate.probes.insert(
            (site, Check::Assets),
            Probe {
                status: if bit == b'1' { 200 } else { 503 },
                ..sample
            },
        );
    }
    gate
}

fn oracle() -> Value {
    serde_json::from_str(include_str!(
        "../../../../docs/design/estate-stdlib/implementation/cases.json"
    ))
    .unwrap()
}

#[test]
fn host_gates_match_the_join_vectors_without_changing_the_sdk_result() {
    let (projection, attachments) = routed();
    for case in oracle()["joins"].as_array().unwrap() {
        let group = case["group"].as_str().unwrap();
        let membership = membership(group);
        let rows = readings(
            &attachments,
            case["t2"].as_str().unwrap(),
            case["sockets"].as_str().unwrap(),
        );
        let host = evidence(case["hostTests"].as_str().unwrap());
        let sdk = || {
            projection
                .listeners
                .keys()
                .filter(|key| key.kind == ListenerKind::Edge)
                .enumerate()
                .filter_map(|(index, key)| {
                    let join = Join::freeze(&projection, key, &membership, &attachments).ok()?;
                    if case["t1"].as_str().unwrap().as_bytes()[index] == b'1' {
                        return None;
                    }
                    let scoped: Vec<_> = rows
                        .iter()
                        .filter(|row| join.group.contains(&row.producer))
                        .cloned()
                        .collect();
                    matches!(
                        join.evaluate(&scoped, Time(12)).unwrap(),
                        JoinState::Ready(_)
                    )
                    .then_some(if key.site == "east" {
                        "east"
                    } else {
                        "west"
                    })
                })
                .collect::<BTreeSet<_>>()
        };
        let proposed = sdk();
        let permitted = host.offer(&proposed, group == "common", Time(12));
        let short = |sites: &BTreeSet<&str>| {
            serde_json::to_value(
                sites
                    .iter()
                    .map(|site| if *site == "east" { "E" } else { "W" })
                    .collect::<Vec<_>>(),
            )
            .unwrap()
        };
        assert_eq!(short(&proposed), case["offer"], "{}", case["id"]);
        assert_eq!(
            short(&permitted),
            case["hostDispatchable"],
            "{}",
            case["id"]
        );
        assert_eq!(sdk(), proposed);
        assert!(
            host.offer(&proposed, group == "common", Time(20))
                .is_empty()
        );
        assert_eq!(sdk(), proposed);
        assert!(
            Gate::default()
                .offer(&proposed, group == "common", Time(12))
                .is_empty()
        );
        assert_eq!(sdk(), proposed);
    }
}

#[test]
fn service_repair_and_incarnation_changes_have_different_effects() {
    let eligible = ["east", "west"].into();
    let mut host = evidence("11");
    let revision = digest("same-sdk-output");
    let before = host.offer(&eligible, true, Time(12));
    assert_eq!(before, eligible);
    host.probes
        .get_mut(&("west", Check::Public))
        .unwrap()
        .served_site = "east";
    assert!(host.offer(&eligible, true, Time(12)).is_empty());
    let mut reopened_host = host.clone();
    assert!(reopened_host.offer(&eligible, true, Time(12)).is_empty());
    reopened_host
        .probes
        .get_mut(&("west", Check::Public))
        .unwrap()
        .served_site = "west";
    assert_eq!(reopened_host.offer(&eligible, true, Time(12)), eligible);
    assert_eq!(revision, digest("same-sdk-output"));
    assert!(!reopened_host.current("west", Check::Public, 20, Time(12)));
    assert!(!reopened_host.current("west", Check::Cache, 19, Time(12)));
    let mut wrong_host = evidence("11");
    wrong_host
        .probes
        .get_mut(&("west", Check::Redirect))
        .unwrap()
        .host = "device-admin.example.com";
    assert!(wrong_host.offer(&eligible, true, Time(12)).is_empty());
}

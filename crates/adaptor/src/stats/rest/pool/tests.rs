// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::VecDeque, sync::Mutex};

use bigip_transport::{HttpReply, HttpRequest};
use serde_json::json;

use super::*;

const TARGET: &str = "/P/apps/web";
const POOL: &str = "/mgmt/tm/ltm/pool/~P~apps~web/stats";
const MEMBERS: &str = "/mgmt/tm/ltm/pool/~P~apps~web/members/stats";

struct Fixture {
    reads: Mutex<VecDeque<(&'static str, Value)>>,
    moves_after_sample: bool,
}

impl Fixture {
    fn new(reads: impl IntoIterator<Item = (&'static str, Value)>) -> Self {
        Self {
            reads: Mutex::new(reads.into_iter().collect()),
            moves_after_sample: false,
        }
    }
}

impl HttpExchange for Fixture {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        let body = match request.path.as_str() {
            "/mgmt/tm/sys/version" => json!({"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}
            }}}}}),
            "/mgmt/tm/cm/device" => {
                let member = if self.moves_after_sample && self.reads.lock().unwrap().is_empty() {
                    "other"
                } else {
                    "fixture"
                };
                json!({"items": [{"selfDevice": true, "machineId": member}]})
            }
            path => {
                let (expected, body) = self.reads.lock().unwrap().pop_front().unwrap();
                assert_eq!(path, expected);
                body
            }
        };
        Ok(HttpReply {
            status: 200,
            headers: vec![("X-F5-Api-Status".into(), "fixture diagnostic".into())],
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

fn pool(name: &str) -> Value {
    json!({
        "selfLink": format!("https://localhost{POOL}?ver=21.1.0"),
        "entries": {"pool": {"nestedStats": {"entries": {
            "tmName": {"description": name},
            "status.availabilityState": {"description": "available"},
            "status.enabledState": {"description": "disabled"},
            "status.statusReason": {"description": "Reported disabled"}
        }}}}
    })
}

fn members(name: &str) -> Value {
    json!({
        "selfLink": format!("https://localhost{MEMBERS}?ver=21.1.0"),
        "entries": {"member": {"nestedStats": {"entries": {
            "poolName": {"description": name},
            "addr": {"description": "2001:db8::11%7"},
            "port": {"value": 8443},
            "status.availabilityState": {"description": "unknown"}
        }}}}
    })
}

#[test]
fn reads_only_the_named_pool_and_its_reported_endpoints() {
    let source = Fixture::new([(POOL, pool(TARGET)), (MEMBERS, members(TARGET))]);
    let call = Call::new();
    let samples = RestSamples::connect(&call, &source).unwrap();
    let report = samples
        .pool_health(&call, &TARGET.parse().unwrap())
        .unwrap();

    assert!(source.reads.lock().unwrap().is_empty());
    assert_eq!(report.device.member, "machineId:fixture");
    assert_eq!(report.device.build, "0.0.3");
    assert_eq!(report.pool, TARGET);
    assert_eq!(report.status.availability.as_deref(), Some("available"));
    assert_eq!(report.status.enabled.as_deref(), Some("disabled"));
    assert_eq!(report.status.reason.as_deref(), Some("Reported disabled"));
    assert_eq!(report.members.len(), 1);
    let member = &report.members[0];
    assert_eq!(member.address, "2001:db8::11".parse::<IpAddr>().unwrap());
    assert_eq!(member.route_domain, Some(7));
    assert_eq!(member.port, 8443);
    assert_eq!(member.status.availability.as_deref(), Some("unknown"));
    assert_eq!(member.status.reason, None);
    assert_eq!(report.pool_warning.as_deref(), Some("fixture diagnostic"));
    assert_eq!(
        report.members_warning.as_deref(),
        Some("fixture diagnostic")
    );
}

#[test]
fn refuses_a_wrong_identity_before_reading_members() {
    let mut wrong_link = pool(TARGET);
    wrong_link["selfLink"] = json!(format!("https://other.invalid{POOL}"));
    let mut extra_row = pool(TARGET);
    extra_row["entries"]["other"] = extra_row["entries"]["pool"].clone();
    for body in [pool("/P/other/web"), wrong_link, extra_row] {
        let call = Call::new();
        let samples = RestSamples::connect(&call, Fixture::new([(POOL, body)])).unwrap();
        let error = samples
            .pool_health(&call, &TARGET.parse().unwrap())
            .unwrap_err();
        assert_eq!(error.code, "bigip.rest.reply");
    }
}

#[test]
fn handles_explicit_empty_members_and_refuses_unbound_or_partial_members() {
    let call = Call::new();
    let target: PoolTarget = TARGET.parse().unwrap();
    let empty = json!({"entries": {}});
    let source = Fixture::new([(POOL, pool(TARGET)), (MEMBERS, empty)]);
    let samples = RestSamples::connect(&call, source).unwrap();
    assert!(
        samples
            .pool_health(&call, &target)
            .unwrap()
            .members
            .is_empty()
    );

    let mut partial = members(TARGET);
    partial["nextLink"] = json!(MEMBERS);
    let mut incomplete = members(TARGET);
    incomplete["totalItems"] = json!(2);
    for body in [
        json!({"entries": null}),
        members("/P/other"),
        partial,
        incomplete,
    ] {
        let source = Fixture::new([(POOL, pool(TARGET)), (MEMBERS, body)]);
        let samples = RestSamples::connect(&call, source).unwrap();
        let error = samples.pool_health(&call, &target).unwrap_err();
        assert_eq!(error.code, "bigip.rest.reply");
    }
}

#[test]
fn refuses_a_member_change_after_sampling() {
    let mut source = Fixture::new([(POOL, pool(TARGET)), (MEMBERS, members(TARGET))]);
    source.moves_after_sample = true;
    let call = Call::new();
    let samples = RestSamples::connect(&call, source).unwrap();
    let error = samples
        .pool_health(&call, &TARGET.parse().unwrap())
        .unwrap_err();
    assert_eq!(error.code, "bigip.device.identity-changed");
}

#[test]
fn rejects_ambiguous_names_before_dispatch() {
    for name in ["web", "/web", "/P//web", "/P/../web", "/P/~apps~web"] {
        let error = name.parse::<PoolTarget>().unwrap_err();
        assert_eq!(error.code, "bigip.transport.request");
        assert_eq!(error.delivery, Delivery::NotSent);
    }
}

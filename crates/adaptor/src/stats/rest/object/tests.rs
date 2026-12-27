// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::Mutex;

use bigip_transport::{HttpReply, HttpRequest};
use serde_json::json;

use super::*;

const TARGET: &str = "/P/apps/site";
const ROUTE: &str = "/mgmt/tm/ltm/virtual/~P~apps~site/stats";

struct Exchange {
    reply: Mutex<Option<Json>>,
    change_member: bool,
    route: String,
}

impl Exchange {
    fn new(reply: Json) -> Self {
        Self {
            reply: Mutex::new(Some(reply)),
            change_member: false,
            route: ROUTE.into(),
        }
    }
}

impl HttpExchange for Exchange {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        let body = match request.path.as_str() {
            "/mgmt/tm/sys/version" => json!({"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}
            }}}}}),
            "/mgmt/tm/cm/device" => {
                let member = if self.change_member && self.reply.lock().unwrap().is_none() {
                    "moved"
                } else {
                    "fixture"
                };
                json!({"items": [{"selfDevice": true, "machineId": member}]})
            }
            path if path == self.route => {
                self.reply.lock().unwrap().take().expect("one named read")
            }
            path => panic!("unexpected REST path {path}"),
        };
        Ok(HttpReply {
            status: 200,
            headers: vec![("X-F5-Api-Status".into(), "fixture diagnostic".into())],
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

fn report(name: &str) -> Json {
    json!({
        "selfLink": format!("https://localhost{ROUTE}?ver=21.1.0"),
        "entries": {"one": {"nestedStats": {"entries": {
            "tmName": {"description": name},
            "clientside.bitsIn": {"value": 80},
            "clientside.pktsIn": {"value": 9_007_199_254_740_993_u64},
            "clientside.pktsOut": {"description": "unreadable"},
            "serverside.curConns": {"value": 0},
            "serverside.maxConns": {"value": 11},
            "status.availabilityState": {"description": "available"},
            "status.enabledState": {"description": "disabled"}
        }}}}
    })
}

#[test]
fn reads_the_named_object_and_normalises_each_leg() {
    let source = Exchange::new(report(TARGET));
    let call = Call::new();
    let sampler = RestSamples::connect(&call, &source).unwrap();
    let report = sampler
        .virtual_statistics(&call, &TARGET.parse().unwrap())
        .unwrap();
    assert!(source.reply.lock().unwrap().is_none());
    assert_eq!(report.virtual_server, TARGET);
    assert_eq!(report.route, ROUTE);
    assert_eq!(report.device.member, "machineId:fixture");
    assert_eq!(report.device.build, "0.0.3");
    assert_eq!(report.warning.as_deref(), Some("fixture diagnostic"));

    let find = |name| report.values.iter().find(|value| value.id.name() == name);
    let bytes = find("clientside.bytes-in").unwrap();
    assert_eq!(bytes.unit.as_ref(), "bytes");
    assert_eq!(bytes.sort, Sort::Counter);
    assert_eq!(bytes.value, Value::Integer(10));
    assert_eq!(
        find("clientside.pkts-in").unwrap().value,
        Value::Integer(9_007_199_254_740_993)
    );
    assert_eq!(
        find("serverside.cur-conns").unwrap().value,
        Value::Integer(0)
    );
    assert_eq!(find("serverside.cur-conns").unwrap().sort, Sort::Gauge);
    assert_eq!(find("serverside.max-conns").unwrap().sort, Sort::Maximum);
    assert!(find("serverside.pkts-out").is_none());
    assert!(find("status.reason").is_none());
    assert_eq!(
        find("status.enabled").unwrap().value,
        Value::Text("disabled".into())
    );
    assert_eq!(
        report.refused,
        [StatId::new(VIRTUAL_KIND, "clientside.pkts-out")]
    );
}

#[test]
fn refuses_another_object_origin_or_partial_reply() {
    let mut origin = report(TARGET);
    origin["selfLink"] = json!(format!("https://other.invalid{ROUTE}"));
    let mut duplicate = report(TARGET);
    duplicate["entries"]["two"] = duplicate["entries"]["one"].clone();
    let mut continued = report(TARGET);
    continued["nextLink"] = json!(ROUTE);
    for body in [report("/P/apps/other"), origin, duplicate, continued] {
        let call = Call::new();
        let sampler = RestSamples::connect(&call, Exchange::new(body)).unwrap();
        let problem = sampler
            .virtual_statistics(&call, &TARGET.parse().unwrap())
            .unwrap_err();
        assert_eq!(problem.code, "bigip.rest.reply");
    }
}

#[test]
fn refuses_a_changed_member_and_an_ambiguous_path() {
    let mut source = Exchange::new(report(TARGET));
    source.change_member = true;
    let call = Call::new();
    let sampler = RestSamples::connect(&call, source).unwrap();
    let problem = sampler
        .virtual_statistics(&call, &TARGET.parse().unwrap())
        .unwrap_err();
    assert_eq!(problem.code, "bigip.device.identity-changed");
    for name in ["site", "/site", "/P//site", "/P/../site", "/P/~apps~site"] {
        let problem = name.parse::<VirtualTarget>().unwrap_err();
        assert_eq!(problem.code, "bigip.transport.request");
        assert_eq!(problem.delivery, Delivery::NotSent);
    }
}

#[test]
fn tls_statistics_keep_kind_scope_and_unclassified_native_numbers() {
    let call = Call::new();
    for kind in [TlsProfileKind::ClientSsl, TlsProfileKind::ServerSsl] {
        let target = TlsProfileTarget::new(kind, "/P/shared-tls").unwrap();
        let route = target.endpoint.as_str();
        let (stat_kind, _, native_kind) = kind.native();
        let body = json!({
            "kind": native_kind,
            "selfLink": format!("https://localhost{route}?ver=21.1.0.4"),
            "entries": { "one": { "nestedStats": { "entries": {
                "tmName": { "description": "/P/shared-tls" },
                "common.handshakeFailures": { "value": 0 },
                "common.totalHandshakesSoftware": { "value": 127 },
                "common.totalHandshakesOffload": { "description": "malformed value" }
            }}}}
        });
        let mut source = Exchange::new(body.clone());
        source.route = route.into();
        let sampler = RestSamples::connect(&call, &source).unwrap();
        let result = sampler.tls_profile_statistics(&call, &target).unwrap();
        assert_eq!(result.profile, "/P/shared-tls");
        assert_eq!(result.kind, kind);
        assert!(source.reply.lock().unwrap().is_none());
        let failures = result
            .values
            .iter()
            .find(|statistic| statistic.id == StatId::new(stat_kind, "common.handshake-failures"))
            .unwrap();
        assert_eq!(failures.value, Value::Integer(0));
        assert_eq!(failures.sort, Sort::Number);
        assert_eq!(
            result.refused,
            [StatId::new(stat_kind, "common.total-handshakes-offload")]
        );

        let mut wrong_kind = body;
        wrong_kind["kind"] = json!("tm:ltm:profile:other");
        let mut source = Exchange::new(wrong_kind);
        source.route = route.into();
        let sampler = RestSamples::connect(&call, source).unwrap();
        assert_eq!(
            sampler
                .tls_profile_statistics(&call, &target)
                .unwrap_err()
                .code,
            "bigip.rest.reply"
        );
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::VecDeque, sync::Mutex, time::Duration};

use bigip_transport::HttpReply;
use serde_json::{Value, json};

use super::*;

const CAPTURE: &str = include_str!("../../../../../fixtures/rest-stats.jsonl");
const RULE: &str = "/Common/checkout_rule";
const STATS: &str = "/mgmt/tm/ltm/rule/~Common~checkout_rule/stats";
const CONNECTIONS: &str = "/mgmt/tm/sys/connection?options=cs-server-port,19960,all-properties";

fn evidence(kind: &str, index: usize) -> Value {
    CAPTURE
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|row| row["kind"] == kind)
        .nth(index)
        .unwrap()
}

struct Fixture {
    replies: Mutex<VecDeque<(&'static str, u16, Value)>>,
    changes: bool,
}

impl Fixture {
    fn new<const N: usize>(replies: [(&'static str, u16, Value); N]) -> Self {
        Self {
            replies: Mutex::new(replies.into()),
            changes: false,
        }
    }
}

impl HttpExchange for Fixture {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        let (status, body) = match request.path.as_str() {
            "/mgmt/tm/sys/version" => (
                200,
                json!({"entries": {"version": {"nestedStats": {"entries": {
                    "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.5"}
                }}}}}),
            ),
            "/mgmt/tm/cm/device" => {
                let member = if self.changes && self.replies.lock().unwrap().is_empty() {
                    "other"
                } else {
                    "lab"
                };
                (
                    200,
                    json!({"items": [{"selfDevice": true, "machineId": member}]}),
                )
            }
            path => {
                let (expected, status, body) = self.replies.lock().unwrap().pop_front().unwrap();
                assert_eq!(path, expected);
                assert_eq!(request.header_value("accept"), Some("application/json"));
                (status, body)
            }
        };
        Ok(HttpReply {
            status,
            headers: vec![("X-F5-Api-Status".into(), "fixture warning".into())],
            body: body.to_string().into_bytes(),
        })
    }
}

#[test]
fn timing_preserves_zero_missing_and_large_counters_and_checks_baselines() {
    let before = evidence(bigip_profiler::RULE_STATS_KIND, 0);
    let mut after = evidence(bigip_profiler::RULE_STATS_KIND, 1);
    let fields = after["entries"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap()["nestedStats"]["entries"]
        .as_object_mut()
        .unwrap();
    fields.remove("aborts");
    fields.get_mut("totalExecutions").unwrap()["value"] = json!(9_007_199_254_740_993_u64);
    let fixture = Fixture::new([(STATS, 200, before), (STATS, 200, after)]);
    let call = Call::new();
    let samples = RestSamples::connect(&call, &fixture).unwrap();
    let rule = RULE.parse().unwrap();
    let before = samples.rule_timing(&call, &rule).unwrap();
    let mut after = samples.rule_timing(&call, &rule).unwrap();
    assert_eq!(before.timing.warning.as_deref(), Some("fixture warning"));
    assert_eq!(before.timing.events[0].aborts, Some(Counter(0)));
    assert_eq!(after.timing.events[0].aborts, None);
    assert_eq!(
        serde_json::to_value(&after).unwrap()["timing"]["events"][0]["executions"],
        "9007199254740993"
    );
    let interval = Duration::from_secs(5);
    assert_eq!(
        after.execution_deltas(&before, interval)[0].elapsed_nanoseconds,
        Counter(5_000_000_000)
    );
    assert_eq!(before.execution_deltas(&after, interval).len(), 0);
    after.timing.generation = Some(Counter(0));
    assert_eq!(after.execution_deltas(&before, interval).len(), 0);
    assert!(fixture.replies.lock().unwrap().is_empty());
}

#[test]
fn connections_keep_each_endpoint_and_leg_and_allow_a_missing_origin() {
    let body = evidence(CONNECTION_STATS_KIND, 0);
    let mut client_only = body.clone();
    let fields = client_only["entries"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap()["nestedStats"]["entries"]
        .as_object_mut()
        .unwrap();
    fields.insert(
        "csClientAddr".into(),
        json!({"description": "2001:db8::1%0"}),
    );
    fields.retain(|name, _| !name.starts_with("ss"));
    let fixture = Fixture::new([(CONNECTIONS, 200, body), (CONNECTIONS, 200, client_only)]);
    let call = Call::new();
    let samples = RestSamples::connect(&call, &fixture).unwrap();
    let query = ConnectionQuery {
        listener_port: 19_960,
    };
    let sample = samples.connections(&call, query).unwrap();
    let [row] = sample.table.connections.as_slice() else {
        panic!("expected one connection");
    };
    assert_eq!(row.client.address.to_string(), "192.0.2.80");
    assert_eq!(row.listener.port, Some(19_960));
    assert_eq!(row.appliance.as_ref().unwrap().port, Some(15_201));
    assert_eq!(row.origin.as_ref().unwrap().port, Some(19_990));
    assert_eq!(row.ip_protocol, Some(6));
    assert_eq!(row.client_leg.bytes_received, Some(Counter(2512)));
    assert_eq!(row.origin_leg.packets_received, Some(Counter(4)));
    let sample = samples.connections(&call, query).unwrap();
    let row = &sample.table.connections[0];
    assert_eq!(row.client.address.to_string(), "2001:db8::1%0");
    assert!(row.appliance.is_none());
    assert!(row.origin.is_none());
    assert!(row.origin_leg.bytes_sent.is_none());
    assert!(fixture.replies.lock().unwrap().is_empty());
}

#[test]
fn an_idle_listener_has_no_connections_and_a_broken_reply_is_an_error() {
    let link = format!("https://localhost{CONNECTIONS}&ver=21.1.0");
    let idle = json!({"kind": CONNECTION_STATS_KIND, "selfLink": link});
    let with = |name: &str, value: Value| {
        let mut body = idle.clone();
        body[name] = value;
        body
    };
    let no_link = json!({"kind": CONNECTION_STATS_KIND});
    let broken = [
        no_link,
        with("kind", json!("tm:sys:other:stats")),
        with("entries", Value::Null),
        with("message", json!("the statistics are not ready")),
        with(
            "apiRawValues",
            json!({"apiAnonymous": "Sys::Connections\nready no\n"}),
        ),
        with("apiRawValues", json!({})),
    ];
    let query = ConnectionQuery {
        listener_port: 19_960,
    };
    let call = Call::new();
    let read = |body: Value| {
        let fixture = Fixture::new([(CONNECTIONS, 200, body)]);
        let samples = RestSamples::connect(&call, &fixture).unwrap();
        samples.connections(&call, query)
    };
    // 21.1.0.4 also sends the title of the empty table.
    let titled = with(
        "apiRawValues",
        json!({"apiAnonymous": "Sys::Connections\n"}),
    );
    for body in [idle.clone(), titled] {
        let sample = read(body).unwrap();
        assert_eq!(sample.table.connections, [] as [Connection; 0]);
        assert_eq!(sample.table.warning.as_deref(), Some("fixture warning"));
    }
    for body in broken {
        assert_eq!(
            read(body.clone()).unwrap_err().code,
            "bigip.rest.reply",
            "{body}"
        );
    }
}

#[test]
fn timing_rejects_foreign_links_reports_role_denial_and_checks_the_peer() {
    let call = Call::new();
    let rule = RULE.parse().unwrap();
    let before = evidence(bigip_profiler::RULE_STATS_KIND, 0);
    let mut foreign = before.clone();
    foreign["selfLink"] = json!(format!("https://other.invalid{STATS}"));
    let fixture = Fixture {
        changes: true,
        ..Fixture::new([
            (STATS, 200, foreign),
            (
                STATS,
                401,
                json!({"code": 401, "message": "user doesn't have access to show ltm rule", "apiError": 1}),
            ),
            (STATS, 200, before),
        ])
    };
    let samples = RestSamples::connect(&call, &fixture).unwrap();
    assert_eq!(
        samples.rule_timing(&call, &rule).unwrap_err().class,
        Class::Integrity
    );
    assert_eq!(
        samples.rule_timing(&call, &rule).unwrap_err().class,
        Class::Denied
    );
    assert_eq!(
        samples.rule_timing(&call, &rule).unwrap_err().code,
        "bigip.device.identity-changed"
    );
}

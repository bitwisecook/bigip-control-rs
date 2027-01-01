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
fn connections_reject_other_origins_filters_and_incomplete_tables() {
    let body = evidence(CONNECTION_STATS_KIND, 0);
    let link = body["selfLink"].as_str().unwrap();
    let cases = [
        (
            "foreign origin",
            200,
            json!(link.replace("https://localhost", "https://other.invalid")),
        ),
        ("wrong port", 200, json!(link.replace("19960", "19961"))),
        (
            "foreign path",
            200,
            json!(link.replace("/sys/connection?", "/sys/connection/stats?")),
        ),
        ("no query", 200, json!("/mgmt/tm/sys/connection")),
        (
            "duplicate options",
            200,
            json!(format!(
                "{link}&options=cs-server-port,19960,all-properties"
            )),
        ),
        (
            "extra options",
            200,
            json!(format!("{link}&partition=Other")),
        ),
        (
            "duplicate version",
            200,
            json!(format!("{link}&ver=21.1.0.1")),
        ),
        ("partial HTTP content", 206, json!(link)),
    ];
    let call = Call::new();
    let query = ConnectionQuery {
        listener_port: 19_960,
    };
    let read = |status, body| {
        let fixture = Fixture::new([(CONNECTIONS, status, body)]);
        let sampler = RestSamples::connect(&call, &fixture).unwrap();
        sampler.connections(&call, query)
    };
    for (label, status, link) in cases {
        for has_rows in [true, false] {
            let mut response = body.clone();
            response["selfLink"] = link.clone();
            if !has_rows {
                response.as_object_mut().unwrap().remove("entries");
            }
            assert_eq!(
                read(status, response).unwrap_err().code,
                "bigip.rest.reply",
                "{label}"
            );
        }
    }

    let mut response = body.clone();
    response["nextLink"] = json!(format!("{link}&page=2"));
    assert_eq!(read(200, response).unwrap_err().code, "bigip.rest.reply");
    let mut response = body;
    response["selfLink"] = json!(
        "/mgmt/tm/sys/connection?ver=21.1.0.1&options=cs-server-port%2c19960%2call-properties"
    );
    assert_eq!(read(200, response).unwrap().table.connections.len(), 1);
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

#[test]
fn the_ltm_log_starts_at_a_time_and_a_range_without_a_record_is_empty() {
    const PATH: &str = "/mgmt/tm/sys/log/ltm/stats?options=range,2024-02-29T23:59:59Z";
    let since = UNIX_EPOCH + Duration::from_millis(1_709_251_199_900);
    let log =
        |text: &str| json!({"kind": "tm:sys:log:logstats", "apiRawValues": {"apiAnonymous": text}});
    let refusal = |text: &str| json!({"code": 400, "message": text, "apiError": 3});
    let fixture = Fixture::new([
        (PATH, 200, log("second\nfirst\n")),
        (
            PATH,
            400,
            refusal("No log message found that matches query. File may be empty\n"),
        ),
        (PATH, 400, refusal("another refusal")),
        (PATH, 200, json!({"kind": "tm:sys:log:logstats"})),
    ]);
    let call = Call::new();
    let samples = RestSamples::connect(&call, &fixture).unwrap();
    assert_eq!(samples.ltm_log(&call, since).unwrap(), "second\nfirst\n");
    assert_eq!(samples.ltm_log(&call, since).unwrap(), "");
    let refused = samples.ltm_log(&call, since).unwrap_err();
    assert_eq!(refused.code, "bigip.rest.400");
    let invalid = samples.ltm_log(&call, since).unwrap_err();
    assert_eq!(invalid.code, "bigip.rest.reply");
    let early = samples.ltm_log(&call, UNIX_EPOCH - Duration::from_secs(1));
    assert_eq!(early.unwrap_err().delivery, Delivery::NotSent);
    assert!(fixture.replies.lock().unwrap().is_empty());
}

#[test]
fn a_notice_in_place_of_a_long_log_is_an_error() {
    let path = "/mgmt/tm/sys/log/ltm/stats?options=range,1970-01-01T00:00:00Z";
    let log =
        |text: &str| json!({"kind": "tm:sys:log:logstats", "apiRawValues": {"apiAnonymous": text}});
    let notice =
        "Maximum line count (10000) exceeded\nSpecify a narrower range or increase maximum\n";
    let quoted = "Dec 24 15:04:05 lab info tmsh[1]: Maximum line count (10000) exceeded\n";
    let fixture = Fixture::new([(path, 200, log(notice)), (path, 200, log(quoted))]);
    let call = Call::new();
    let samples = RestSamples::connect(&call, &fixture).unwrap();
    let problem = samples.ltm_log(&call, UNIX_EPOCH).unwrap_err();
    assert_eq!(problem.code, "bigip.log.too-many-lines");
    assert_eq!(problem.class, Class::Invalid);
    assert_eq!(problem.native.text.as_deref(), Some(notice));
    assert_eq!(samples.ltm_log(&call, UNIX_EPOCH).unwrap(), quoted);
}

#[test]
fn an_empty_log_of_another_member_is_refused() {
    let path = "/mgmt/tm/sys/log/ltm/stats?options=range,1970-01-01T00:00:00Z";
    let empty = json!({"code": 400, "message": "No log message found", "apiError": 3});
    let fixture = Fixture {
        changes: true,
        ..Fixture::new([(path, 400, empty)])
    };
    let call = Call::new();
    let samples = RestSamples::connect(&call, &fixture).unwrap();
    let problem = samples.ltm_log(&call, UNIX_EPOCH).unwrap_err();
    assert_eq!(problem.code, "bigip.device.identity-changed");
}

#[test]
fn the_start_of_a_range_is_a_date_in_utc() {
    for (seconds, text) in [
        (0, "1970-01-01T00:00:00Z"),
        (951_782_400, "2000-02-29T00:00:00Z"),
        (1_798_761_599, "2026-12-31T23:59:59Z"),
        (4_107_542_400, "2100-03-01T00:00:00Z"),
        (253_402_300_799, "9999-12-31T23:59:59Z"),
    ] {
        let time = UNIX_EPOCH + Duration::from_secs(seconds);
        assert_eq!(utc(time).as_deref(), Some(text));
    }
    let late = UNIX_EPOCH + Duration::from_secs(253_402_300_799) + Duration::from_secs(1);
    assert_eq!(utc(late), None);
}

#[test]
fn a_connection_lookup_matches_a_tuple_across_both_legs() {
    const PATH: &str = "/mgmt/tm/sys/connection?options=cs-client-addr,2001:db8::80%2542,cs-client-port,36194,cs-server-port,19960,ss-client-port,15201,ss-server-addr,192.0.2.80,ss-server-port,19990,all-properties";
    let query = ConnectionLookup::new(
        ConnectionEnd::Client,
        EndpointMatch::Socket {
            ip: "2001:db8::80".parse().unwrap(),
            route_domain: Some(42),
            port: 36_194,
        },
        NonZeroUsize::new(1).unwrap(),
    )
    .with_endpoint(
        ConnectionEnd::Listener,
        EndpointMatch::Port { port: 19_960 },
    )
    .with_endpoint(
        ConnectionEnd::TranslatedSource,
        EndpointMatch::Port { port: 15_201 },
    )
    .with_endpoint(
        ConnectionEnd::Origin,
        EndpointMatch::Socket {
            ip: "192.0.2.80".parse().unwrap(),
            route_domain: None,
            port: 19_990,
        },
    );
    let mut body = evidence(CONNECTION_STATS_KIND, 0);
    body["selfLink"] = json!(format!(
        "https://localhost{}&ver=21.1.0",
        PATH.replace(',', "%2C")
    ));
    let key = body["entries"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    body["entries"][&key]["nestedStats"]["entries"]["csClientAddr"] =
        json!({"description": "2001:db8::80%42"});

    let call = Call::new();
    let read = |response| {
        let fixture = Fixture::new([(PATH, 200, response)]);
        let result = RestSamples::connect(&call, &fixture)
            .unwrap()
            .lookup_connections(&call, query.clone());
        assert!(fixture.replies.lock().unwrap().is_empty());
        result
    };
    let sample = read(body.clone()).unwrap();
    assert_eq!(sample.query, query);
    assert_eq!(sample.connections.len(), 1);
    assert_eq!(sample.connections[0].client.address.route_domain, Some(42));
    assert_eq!(
        sample.connections[0].origin.as_ref().unwrap().port,
        Some(19_990)
    );

    for (field, state) in [
        ("csClientAddr", json!({"description": "2001:db8::80%43"})),
        (
            "csClientAddr",
            json!({"description": "2001:db8::80%4294967296"}),
        ),
        ("ssClientPort", json!({"value": 15_202})),
        ("ssServerPort", json!({"value": 19_991})),
        ("ssServerAddr", json!(null)),
    ] {
        let mut outside = body.clone();
        outside["entries"][&key]["nestedStats"]["entries"][field] = state;
        assert_eq!(
            read(outside).unwrap_err().code,
            "bigip.rest.reply",
            "{field}"
        );
    }
    let mut over_limit = body.clone();
    over_limit["entries"]["second"] = body["entries"][&key].clone();
    assert_eq!(
        read(over_limit).unwrap_err().code,
        "bigip.connection.row-limit"
    );
    body.as_object_mut().unwrap().remove("entries");
    body["selfLink"] = json!(format!("{}&ver=21.1.0", PATH.replace(',', "+")));
    assert_eq!(read(body).unwrap().connections, [] as [Connection; 0]);
}

#[test]
fn a_lookup_checks_its_budget_and_selectors_before_reading() {
    let identity = DeviceIdentity {
        member: "machineId:lab".into(),
        version: "21.1.0.4".into(),
        build: "0.0.5".into(),
    };
    let call = Call::new();
    let fixture = Fixture::new([]);
    let samples = RestSamples::pinned(&fixture, identity);
    for input in [
        json!({"endpoints": {}, "max_rows": 1}),
        json!({"endpoints": {"origin": {"type": "port", "port": 0}}, "max_rows": 1}),
    ] {
        let problem = samples
            .lookup_connections(&call, serde_json::from_value(input).unwrap())
            .unwrap_err();
        assert_eq!(problem.delivery, Delivery::NotSent);
    }
}

fn run_async_lookup(
    fixture: &Fixture,
    identity: &DeviceIdentity,
    query: ConnectionLookup,
    abort_on: Option<&str>,
) -> (Result<ConnectionLookupSample, Problem>, Vec<String>) {
    use bigip_transport::page_path;
    use std::{
        future::ready,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    let call = Call::new();
    let mut paths = Vec::new();
    let result = {
        let mut lookup = pin!(lookup_connections_over(
            &call,
            identity,
            query,
            |request| {
                let result = fixture.exchange(&call, &request);
                if abort_on == Some(request.path.as_str()) {
                    call.cancel();
                }
                paths.push(request.path);
                ready(result)
            },
            |link| page_path(link, None),
        ));
        let Poll::Ready(result) = lookup
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        else {
            panic!("fixture replies immediately")
        };
        result
    };
    (result, paths)
}

#[test]
fn asynchronous_lookup_verifies_its_scope_and_surrounding_identity() {
    let query = ConnectionLookup::new(
        ConnectionEnd::Listener,
        EndpointMatch::Port { port: 19_960 },
        NonZeroUsize::new(1).unwrap(),
    );
    let identity = DeviceIdentity {
        member: "machineId:lab".into(),
        version: "21.1.0.4".into(),
        build: "0.0.5".into(),
    };
    let normal = evidence(CONNECTION_STATS_KIND, 0);
    let mut foreign = normal.clone();
    foreign["selfLink"] = json!(format!("https://other.invalid{CONNECTIONS}"));
    let mut oversized = normal.clone();
    let another = oversized["entries"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .clone();
    oversized["entries"]["another"] = another;
    let version = "/mgmt/tm/sys/version";
    let member = "/mgmt/tm/cm/device";
    let all = [version, member, CONNECTIONS, version, member];
    let through_table = &all[..3];
    for (body, status, changed, abort_on, expected_paths, expected_code) in [
        (normal.clone(), 200, false, None, all.as_slice(), None),
        (
            normal.clone(),
            200,
            true,
            None,
            all.as_slice(),
            Some("bigip.device.identity-changed"),
        ),
        (
            normal.clone(),
            200,
            false,
            Some(CONNECTIONS),
            through_table,
            Some("bigip.call.cancelled"),
        ),
        (
            normal,
            429,
            false,
            None,
            through_table,
            Some("bigip.rest.429"),
        ),
        (
            oversized,
            200,
            false,
            None,
            all.as_slice(),
            Some("bigip.connection.row-limit"),
        ),
        (
            foreign,
            200,
            false,
            None,
            through_table,
            Some("bigip.rest.reply"),
        ),
    ] {
        let fixture = Fixture {
            changes: changed,
            ..Fixture::new([(CONNECTIONS, status, body)])
        };
        let (result, paths) = run_async_lookup(&fixture, &identity, query.clone(), abort_on);
        assert_eq!(paths, expected_paths);
        if let Some(code) = expected_code {
            assert_eq!(result.unwrap_err().code, code);
        } else {
            let result = result.unwrap();
            assert_eq!(result.device, identity);
            assert_eq!(result.query, query);
            assert_eq!(
                result.connections[0].origin.as_ref().unwrap().port,
                Some(19_990)
            );
            assert_eq!(result.warning.as_deref(), Some("fixture warning"));
        }
    }
}

#[test]
fn rrd_history_uses_one_read_only_utility_on_the_pinned_rest_member() {
    struct Utility {
        requests: Mutex<Vec<String>>,
        changed: bool,
    }

    impl HttpExchange for Utility {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let mut requests = self.requests.lock().unwrap();
            requests.push(request.path.clone());
            let body = match request.path.as_str() {
                "/mgmt/tm/sys/version" => {
                    json!({"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.5"}
                    }}}}})
                }
                "/mgmt/tm/cm/device" => json!({"items": [{"selfDevice": true, "machineId":
                    if self.changed && requests.len() == 5 { "other" } else { "lab" }}]}),
                "/mgmt/tm/util/bash" => {
                    assert_eq!(request.method, "POST");
                    let request: Value = serde_json::from_slice(&request.body).unwrap();
                    assert_eq!(request["command"], "run");
                    let args = request["utilCmdArgs"].as_str().unwrap();
                    assert!(args.contains("rrdtool fetch /var/rrd/connections AVERAGE --resolution 60 --start 1700000000 --end 1700000120"));
                    assert!(args.contains("unset RRDCACHED_ADDRESS"));
                    json!({"kind": "tm:util:bash:runstate", "commandResult": concat!(
                        "curserverconns curclientconns\n1700000040: 6 12\n1700000100: NaN 14\n",
                        "\n__bigip_shell_status=0\n"
                    )})
                }
                path => panic!("unexpected route {path}"),
            };
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: body.to_string().into_bytes(),
            })
        }
    }

    let query = crate::stats::rrd::Query::new(
        crate::stats::rrd::Dataset::Connections,
        1_700_000_000,
        1_700_000_120,
        60,
    )
    .unwrap();
    let expected = DeviceIdentity {
        member: "machineId:lab".into(),
        version: "21.1.0.4".into(),
        build: "0.0.5".into(),
    };
    let call = Call::new();
    for changed in [false, true] {
        let fixture = Utility {
            requests: Mutex::new(Vec::new()),
            changed,
        };
        let result = RestSamples::pinned(&fixture, expected.clone()).rrd_history(&call, query);
        if changed {
            assert_eq!(result.unwrap_err().code, "bigip.device.identity-changed");
        } else {
            let sample = result.unwrap();
            assert_eq!(sample.device, expected);
            assert_eq!(sample.history.rows[0].values, [Some(12.), Some(6.)]);
            assert_eq!(sample.history.rows[1].values, [Some(14.), None]);
        }
        assert_eq!(
            *fixture.requests.lock().unwrap(),
            [
                "/mgmt/tm/sys/version",
                "/mgmt/tm/cm/device",
                "/mgmt/tm/util/bash",
                "/mgmt/tm/sys/version",
                "/mgmt/tm/cm/device",
            ]
        );
    }
}

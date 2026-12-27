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
    seen: Mutex<Vec<String>>,
    changes: bool,
}

impl Fixture {
    fn new<const N: usize>(replies: [(&'static str, u16, Value); N]) -> Self {
        Self {
            replies: Mutex::new(replies.into()),
            seen: Mutex::new(Vec::new()),
            changes: false,
        }
    }
}

impl HttpExchange for Fixture {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        self.seen.lock().unwrap().push(request.path.clone());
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
fn connection_search_checks_native_coverage_and_local_bounds() {
    let body = evidence(CONNECTION_STATS_KIND, 0);
    let mut two_rows = body.clone();
    let rows = two_rows["entries"].as_object_mut().unwrap();
    rows.insert("second".into(), rows.values().next().unwrap().clone());
    let mut wrong_link = body.clone();
    wrong_link["selfLink"] = json!("https://localhost/mgmt/tm/sys/connection");
    let mut duplicate_options = body.clone();
    duplicate_options["selfLink"] = json!(format!(
        "https://localhost{CONNECTIONS}&options=cs-server-port,443,all-properties"
    ));
    let mut wrong_row = body.clone();
    wrong_row["entries"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap()["nestedStats"]["entries"]["csServerPort"]["value"] = json!(443);
    let reply_bytes = body.to_string().len();
    let idle = json!({
        "kind": CONNECTION_STATS_KIND,
        "selfLink": format!("https://localhost{CONNECTIONS}"),
        "apiRawValues": {"apiAnonymous": "Sys::Connections\n"},
    });
    let fixture = Fixture::new([
        (CONNECTIONS, 200, body.clone()),
        (CONNECTIONS, 200, body),
        (CONNECTIONS, 200, two_rows),
        (CONNECTIONS, 200, idle),
        (CONNECTIONS, 200, wrong_link),
        (CONNECTIONS, 200, duplicate_options),
        (CONNECTIONS, 200, wrong_row),
        (
            CONNECTIONS,
            401,
            json!({"code": 401, "apiError": 1, "message": "user doesn't have access to show sys connection"}),
        ),
    ]);
    let call = Call::new();
    let samples = RestSamples::connect(&call, &fixture).unwrap();
    let query = ConnectionQuery {
        listener_port: 19_960,
    };
    let one_row = NonZeroUsize::new(1).unwrap();
    fixture.seen.lock().unwrap().clear();
    let device_limit = samples
        .search_connections(
            &call,
            query,
            ConnectionReadLimit::Device { max_rows: one_row },
        )
        .unwrap_err();
    assert_eq!(device_limit.code, "bigip.connection.device-limit");
    assert_eq!(device_limit.class, Class::Unsupported);
    assert_eq!(device_limit.delivery, Delivery::NotSent);
    let zero_port = samples
        .search_connections(
            &call,
            ConnectionQuery { listener_port: 0 },
            ConnectionReadLimit::Local(ConnectionLocalLimits {
                max_decode_bytes: one_row,
                max_rows: one_row,
            }),
        )
        .unwrap_err();
    assert_eq!(zero_port.code, "bigip.connection.listener-port");
    assert_eq!(zero_port.delivery, Delivery::NotSent);
    assert!(fixture.seen.lock().unwrap().is_empty());

    let search = |max_decode_bytes| {
        samples.search_connections(
            &call,
            query,
            ConnectionReadLimit::Local(ConnectionLocalLimits {
                max_decode_bytes: NonZeroUsize::new(max_decode_bytes).unwrap(),
                max_rows: one_row,
            }),
        )
    };
    let result = search(reply_bytes).unwrap();
    assert_eq!(result.sample.device.version, "21.1.0.4");
    assert_eq!(result.sample.table.query, query);
    assert_eq!(result.sample.table.connections.len(), 1);
    assert_eq!(
        result.sample.table.warning.as_deref(),
        Some("fixture warning")
    );
    assert_eq!(result.rest_path, CONNECTIONS);
    assert_eq!(result.coverage, ConnectionCoverage::NativeReply);
    for (bytes, unit) in [(reply_bytes - 1, "decode bytes"), (usize::MAX, "rows")] {
        let problem = search(bytes).unwrap_err();
        assert_eq!(problem.code, "bigip.connection.local-limit");
        assert_eq!(problem.delivery, Delivery::Answered);
        assert!(problem.message.ends_with(unit));
    }
    let idle = search(usize::MAX).unwrap();
    assert!(idle.sample.table.connections.is_empty());
    assert_eq!(idle.coverage, ConnectionCoverage::NativeReply);
    for _ in 0..3 {
        assert_eq!(search(usize::MAX).unwrap_err().class, Class::Integrity);
    }
    assert_eq!(search(usize::MAX).unwrap_err().class, Class::Denied);
    assert!(fixture.replies.lock().unwrap().is_empty());
    assert_eq!(
        fixture
            .seen
            .lock()
            .unwrap()
            .iter()
            .filter(|path| path.as_str() == CONNECTIONS)
            .count(),
        8
    );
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
fn capped_log_window_preserves_native_text_and_coverage() {
    use super::logs::{LogCoverage, LtmLogWindow};

    const PATH: &str =
        "/mgmt/tm/sys/log/ltm/stats?options=range,1970-01-01T00:00:01Z--indefinite,lines,2";
    const BETWEEN: &str = "/mgmt/tm/sys/log/ltm/stats?options=range,1970-01-01T00:00:01Z--1970-01-01T00:00:02Z,lines,2";
    let window = LtmLogWindow {
        since: UNIX_EPOCH + Duration::from_millis(1_900),
        until: None,
        max_lines: 2.try_into().unwrap(),
        max_decode_bytes: 4096.try_into().unwrap(),
    };
    let log = |text| {
        json!({
            "kind": LOG_KIND,
            "selfLink": format!("https://localhost{PATH}"),
            "apiRawValues": {"apiAnonymous": text},
        })
    };
    let capped = log("second\nfirst\n");
    let capped_bytes = capped.to_string().len();
    let fixture = Fixture::new([
        (
            BETWEEN,
            200,
            json!({"kind": LOG_KIND, "apiRawValues": {"apiAnonymous": "bounded\n"}}),
        ),
        (PATH, 200, log("")),
        (
            PATH,
            400,
            json!({"code": 400, "apiError": 3, "message": "No log message found that matches query. File may be empty\n"}),
        ),
        (PATH, 200, log("record\n")),
        (PATH, 200, capped.clone()),
        (PATH, 200, capped),
        (PATH, 200, log("first\nsecond\nthird\n")),
        (PATH, 200, log("Maximum line count (10000) exceeded\n")),
        (
            PATH,
            401,
            json!({"code": 401, "apiError": 1, "message": "user doesn't have access to show sys log ltm"}),
        ),
    ]);
    let call = Call::new();
    let samples = RestSamples::connect(&call, &fixture).unwrap();
    fixture.seen.lock().unwrap().clear();
    let invalid = LtmLogWindow {
        until: Some(UNIX_EPOCH + Duration::from_millis(1_999)),
        ..window
    };
    let problem = samples.read_ltm_log(&call, invalid).unwrap_err();
    assert_eq!(problem.code, "bigip.log.window");
    assert_eq!(problem.delivery, Delivery::NotSent);
    assert!(fixture.seen.lock().unwrap().is_empty());
    let since = LtmLogWindow {
        until: Some(UNIX_EPOCH + Duration::from_secs(2)),
        ..window
    };
    assert_eq!(
        samples.read_ltm_log(&call, since).unwrap().rest_path,
        BETWEEN
    );
    for _ in 0..2 {
        let empty = samples.read_ltm_log(&call, window).unwrap();
        assert_eq!(empty.line_count, 0);
        assert_eq!(empty.text, "");
        assert_eq!(empty.coverage, LogCoverage::NoRecordsReported);
    }
    let sample = samples.read_ltm_log(&call, window).unwrap();
    assert_eq!(sample.coverage, LogCoverage::NativeReply);
    assert_eq!(sample.device.member, "machineId:lab");
    assert_eq!(sample.rest_path, PATH);
    assert_eq!(sample.warning.as_deref(), Some("fixture warning"));
    let capped = samples
        .read_ltm_log(
            &call,
            LtmLogWindow {
                max_decode_bytes: capped_bytes.try_into().unwrap(),
                ..window
            },
        )
        .unwrap();
    assert_eq!(capped.text, "second\nfirst\n");
    assert_eq!(capped.line_count, 2);
    assert_eq!(capped.coverage, LogCoverage::LineCapReached);
    assert!(!format!("{capped:?}").contains("second"));
    let small = LtmLogWindow {
        max_decode_bytes: (capped_bytes - 1).try_into().unwrap(),
        ..window
    };
    for (request, code) in [
        (small, "bigip.log.byte-limit"),
        (window, "bigip.log.line-limit"),
        (window, "bigip.log.too-many-lines"),
    ] {
        let problem = samples.read_ltm_log(&call, request).unwrap_err();
        assert_eq!(problem.code, code);
        assert_eq!(problem.delivery, Delivery::Answered);
        assert!(problem.native.text.is_none());
    }
    let denied = samples.read_ltm_log(&call, window).unwrap_err();
    assert_eq!(denied.class, Class::Denied);
    assert!(fixture.replies.lock().unwrap().is_empty());
    assert_eq!(
        fixture
            .seen
            .lock()
            .unwrap()
            .iter()
            .filter(|path| path.as_str() == PATH)
            .count(),
        8,
    );
}

#[test]
fn capped_log_rejects_other_sources_and_any_identity_change() {
    use super::logs::LtmLogWindow;

    const PATH: &str =
        "/mgmt/tm/sys/log/ltm/stats?options=range,1970-01-01T00:00:00Z--indefinite,lines,1";
    let window = LtmLogWindow {
        since: UNIX_EPOCH,
        until: None,
        max_lines: 1.try_into().unwrap(),
        max_decode_bytes: 4096.try_into().unwrap(),
    };
    let call = Call::new();
    let fixture = Fixture {
        changes: true,
        ..Fixture::new([
            (
                PATH,
                200,
                json!({"kind": LOG_KIND, "selfLink": "/mgmt/tm/sys/log/audit/stats", "apiRawValues": {"apiAnonymous": "record\n"}}),
            ),
            (
                PATH,
                200,
                json!({"kind": LOG_KIND, "apiRawValues": {"apiAnonymous": "record\n"}}),
            ),
        ])
    };
    let samples = RestSamples::connect(&call, &fixture).unwrap();
    assert_eq!(
        samples.read_ltm_log(&call, window).unwrap_err().code,
        "bigip.rest.reply"
    );
    assert_eq!(
        samples.read_ltm_log(&call, window).unwrap_err().code,
        "bigip.device.identity-changed"
    );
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

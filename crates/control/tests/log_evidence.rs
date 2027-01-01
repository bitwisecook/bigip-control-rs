// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::time::{Duration, SystemTime};

use bigip_control::logs::{
    ConfigAction, LogEvidence, LogGap, LogOrigin, LogReader, LogSignal, LogSource, MAX_FRAME_BYTES,
    MonitorState, SessionState,
};
use bigip_control::{DeviceIdentity, pool};

const AUDIT: &[u8] = include_bytes!("fixtures/logs/lab-audit.log");
const LTM: &[u8] = include_bytes!("fixtures/logs/lab-ltm.log");
const SESSION: &[u8] = b"Dec 24 03:55:37 other notice mcpd[20903]: 01070639:5: Pool /Common/backend member 192.0.2.20:443 session status user-disabled.\n";

fn reader(source: LogSource) -> LogReader {
    LogReader::new(LogOrigin {
        authority: "site".into(),
        device: DeviceIdentity {
            member: "machineId:fixture".into(),
            version: "21.1.0.4".into(),
            build: "0.0.3".into(),
        },
        source,
    })
}

#[test]
fn live_audit_frames_keep_success_scope_and_omit_command_payloads() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(12);
    let mut reader = reader(LogSource::Audit);
    let mut result = Vec::new();
    for chunk in AUDIT.chunks(13) {
        reader.push(now, chunk, |event| result.push(event));
    }
    let actions = [
        ConfigAction::Create,
        ConfigAction::Create,
        ConfigAction::Modify,
        ConfigAction::Modify,
        ConfigAction::Delete,
        ConfigAction::Delete,
    ];
    assert_eq!(result.len(), actions.len());
    for (index, (event, action)) in result.iter().zip(actions).enumerate() {
        let code = if index % 2 == 0 {
            "01070417"
        } else {
            "01420002"
        };
        assert_eq!(event.code, Some(code));
        assert_eq!(event.received_at, now);
        assert_eq!(event.origin.authority, "site");
        assert_eq!(event.origin.device.member, "machineId:fixture");
        assert_eq!(
            event.signal,
            LogSignal::Configuration {
                action,
                pool: Some(pool("/Common/support-audit-fixture")),
            }
        );
        let evidence = format!("{event:?}");
        for withheld in [
            "fixture-user",
            "fixture-client",
            "sample-before",
            "sample-after",
            "pid=250",
        ] {
            assert!(!evidence.contains(withheld));
        }
    }
}

#[test]
fn live_monitor_and_session_signals_require_the_provisioned_source_and_app() {
    let now = SystemTime::UNIX_EPOCH;
    let mut events = Vec::new();
    reader(LogSource::Audit).push(now, LTM, |event| events.push(event));
    assert_eq!(events, [] as [LogEvidence; 0]);
    let mut ltm = reader(LogSource::Ltm);
    ltm.push(now, AUDIT, |event| events.push(event));
    assert_eq!(events, [] as [LogEvidence; 0]);
    ltm.push(now, LTM, |event| events.push(event));
    ltm.push(now, SESSION, |event| events.push(event));
    assert_eq!(events.len(), 3);
    for (event, state) in events.iter().zip([MonitorState::Up, MonitorState::Down]) {
        assert_eq!(
            event.signal,
            LogSignal::Monitor {
                pool: pool("/Common/support-monitor-fixture"),
                member: "192.0.2.20:18131".into(),
                state,
            }
        );
    }
    assert_eq!(
        events[2].signal,
        LogSignal::Session {
            pool: pool("/Common/backend"),
            member: "192.0.2.20:443".into(),
            state: SessionState::Disabled,
        }
    );
    let line = std::str::from_utf8(SESSION).unwrap();
    for invalid in [
        line.replace("mcpd", "tmsh"),
        line.replace("20903", "bad"),
        line.replace(":5:", ":8:"),
        line.replace("/Common/backend", "/Common/../backend"),
        line.replace("192.0.2.20:443", "192.0.2.20;443"),
    ] {
        ltm.push(now, invalid.as_bytes(), |_| panic!("unexpected evidence"));
    }
}

#[test]
fn interruption_and_oversize_frames_discard_partial_records() {
    let now = SystemTime::UNIX_EPOCH;
    let mut reader = reader(LogSource::Ltm);
    let mut events: Vec<LogEvidence> = Vec::new();
    let (beginning, end) = SESSION.split_at(SESSION.len() / 2);
    reader.push(now, beginning, |event| events.push(event));
    let buffered = format!("{reader:?}");
    assert!(!buffered.contains("/Common/backend") && !buffered.contains("Dec 24"));
    events.push(reader.interrupted(now));
    reader.push(now, end, |event| events.push(event));
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].signal, LogSignal::Gap(LogGap::Interrupted));
    assert_eq!(events[0].code, None);
    reader.push(now, &vec![b'a'; MAX_FRAME_BYTES], |event| {
        events.push(event);
    });
    assert_eq!(events.len(), 1);
    reader.push(now, beginning, |event| events.push(event));
    reader.push(now, SESSION, |event| events.push(event));
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].signal, LogSignal::Gap(LogGap::OversizeFrame));
    reader.push(now, SESSION, |event| events.push(event));
    assert_eq!(events.len(), 3);
    assert_eq!(events[2].code, Some("01070639"));
}

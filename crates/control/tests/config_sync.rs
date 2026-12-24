// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bigip_control::baseline::ha::{GroupAudit, GroupSync, Revision, SyncBlocker};
use bigip_control::blocking::{Adaptor, CacheOptions, Driver, Estate, Providers};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Problem};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};
use serde_json::{Value, json};

const GROUP: &str = "/Common/pair";
const A: &str = "/Common/a";
const B: &str = "/Common/b";

fn revision(id: u64) -> Revision {
    Revision {
        originator: A.into(),
        id,
        device_data_id: 3,
        timestamp: 7_719_955_126_748_995_803,
    }
}

fn row(device: &str, rev: u64) -> Value {
    json!({ "group": GROUP, "device": device, "revision": revision(rev) })
}

fn report(local: &str, rows: &[Value]) -> Value {
    let own = |device| if local == device { "true" } else { "false" };
    let configured = rows
        .iter()
        .filter_map(|row| row["device"].as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(|name| format!("{name} {{ }}"))
        .collect::<Vec<_>>()
        .join("\n");
    json!({
        "groups": format!("cm device-group {GROUP} {{\n auto-sync disabled\n full-load-on-sync false\n type sync-failover\n devices {{\n {configured}\n }}\n}}"),
        "devices": format!(
            "cm device {A} {{\n    self-device {}\n}}\ncm device {B} {{\n    self-device {}\n}}\n",
            own(A), own(B),
        ),
        "rows": rows,
    })
}

struct Fixture(Value, bool);

impl TmshCarrier for Fixture {
    fn protects_replies(&self) -> bool {
        self.1
    }

    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        assert!(self.1);
        assert!(request.input.is_none());
        let command = request.command.as_deref().unwrap();
        if command == "show sys version" {
            return Ok(TmshReply {
                stdout: "Sys::Version\nMain Package\n  Version  99.1.0\n  Build    0.0.3\n".into(),
                exit: Some(0),
                ..TmshReply::default()
            });
        }

        let encoded = command
            .split_once("<(echo ")
            .unwrap()
            .1
            .split_once(" |")
            .unwrap()
            .0;
        let script = String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap();
        assert!(script.contains("/usr/bin/python -Es -"));
        let input = script
            .split_once("printf %s '")
            .unwrap()
            .1
            .split_once("' |")
            .unwrap()
            .0;
        let script = String::from_utf8(STANDARD.decode(input).unwrap()).unwrap();
        assert!(script.contains("/usr/local/bin/watch_devicegroup_device"));
        assert!(script.contains("recursive self-device"));
        assert!(!script.contains("run /cm config-sync"));
        Ok(TmshReply {
            stdout: format!("{}\n\n__bigip_shell_status=0\n", self.0),
            exit: Some(0),
            ..TmshReply::default()
        })
    }
}

fn open(first: Value, second: Value) -> Adaptor {
    open_with_providers(first, second, Providers::in_memory())
}

fn open_with_providers(first: Value, second: Value, providers: Providers) -> Adaptor {
    let cached = |report| {
        let driver = TmshDriver::new(Connection::tmsh(Fixture(report, true)));
        Driver::from(driver).cached(CacheOptions::new(Duration::from_mins(5)))
    };
    let drivers = [("edge-a", cached(first)), ("edge-b", cached(second))];
    Adaptor::open(drivers, providers).unwrap()
}

fn audit() -> GroupAudit {
    GroupAudit {
        group: GROUP.into(),
        peers: BTreeMap::from([("edge-a".into(), A.into()), ("edge-b".into(), B.into())]),
        expected: revision(12),
    }
}

#[test]
fn each_peer_must_independently_report_exact_members_and_the_expected_revision() {
    let current = [row(A, 12), row(B, 12)];
    let fixtures = [
        (report(B, &current), true),
        (
            report(B, &[row(A, 12), row(B, 12), row(A, 12), row(B, 12)]),
            true,
        ),
        (report(A, &current), false),
        (report(B, &[row(A, 12), row(B, 11)]), false),
        (report(B, &[row(A, 11), row(B, 11)]), false),
        (report(B, &[row(B, 12)]), false),
        (
            report(B, &[row(A, 12), row(B, 12), row("/Common/c", 12)]),
            false,
        ),
        (report(B, &[row(A, 12), row(B, 0)]), false),
    ];
    for (second, converged) in fixtures {
        let estate = Estate::new(open(report(A, &current), second), vec![]);
        let evidence = estate.audit_config_sync(&Call::new(), &audit()).unwrap();
        assert_eq!(evidence.peers.len(), 2);
        assert_eq!(evidence.converged, converged, "{evidence:?}");
    }
}

#[test]
fn refuses_missing_or_ambiguous_evidence() {
    let duplicate = report(A, &[row(A, 12), row(A, 11)]);
    let adaptor = open(duplicate, report(B, &[row(B, 12)]));
    let first = adaptor.device("edge-a").unwrap();
    let error = first.config_sync_group(&Call::new(), GROUP).unwrap_err();
    assert_eq!(error.problem().class, Class::Stale);

    let mut unreported = report(B, &[row(B, 12)]);
    unreported["groups"] = report(A, &[row(A, 12), row(B, 12)])["groups"].clone();
    let adaptor = open(report(A, &[row(A, 12)]), unreported);
    let second = adaptor.device("edge-b").unwrap();
    let error = second.config_sync_group(&Call::new(), GROUP).unwrap_err();
    assert_eq!(error.problem().class, Class::Stale);

    let error = second
        .config_sync_group(&Call::new(), "/Common/absent")
        .unwrap_err();
    assert_eq!(error.problem().class, Class::Stale);
    let error = second
        .config_sync_group(&Call::new(), "relative")
        .unwrap_err();
    assert_eq!(error.problem().class, Class::Invalid);

    let mut invalid = audit();
    invalid.peers.insert("edge-a".into(), B.into());
    let result = invalid.inspect::<Problem>(|_, _| panic!("ambiguous inventory reached I/O"));
    assert_eq!(result.unwrap_err().class, Class::Invalid);
}

fn sync() -> GroupSync {
    GroupSync {
        writer: "edge-a".into(),
        previous: revision(11),
        target: audit(),
    }
}

#[test]
fn sync_preview_requires_the_same_precondition_on_each_peer() {
    let desired = [row(A, 12), row(B, 11)];
    let stable = report(B, &desired);
    let mut automatic = stable.clone();
    automatic["groups"] = json!(
        stable["groups"]
            .as_str()
            .unwrap()
            .replace("auto-sync disabled", "auto-sync enabled")
    );
    let mut inconsistent = stable.clone();
    inconsistent["groups"] = json!(
        stable["groups"]
            .as_str()
            .unwrap()
            .replace("sync-failover", "sync-only")
    );
    let mut wrong_peer_commit = row(B, 11);
    wrong_peer_commit["revision"]["originator"] = json!(B);

    for (peer, blocker) in [
        (stable, None),
        (
            report(B, &[row(A, 12), wrong_peer_commit]),
            Some(SyncBlocker::Revision),
        ),
        (
            report(B, &[row(A, 11), row(B, 11)]),
            Some(SyncBlocker::Revision),
        ),
        (
            report(B, &[row(A, 12), row(B, 12)]),
            Some(SyncBlocker::Revision),
        ),
        (
            report(B, &[row(A, 12), row(B, 0)]),
            Some(SyncBlocker::Revision),
        ),
        (report(A, &desired), Some(SyncBlocker::Membership)),
        (automatic, Some(SyncBlocker::GroupPolicy)),
        (inconsistent, Some(SyncBlocker::GroupPolicy)),
    ] {
        let estate = Estate::new(open(report(A, &desired), peer), vec![]);
        let preview = estate.preview_config_sync(&Call::new(), &sync()).unwrap();
        assert_eq!(preview.blocked.get("edge-b").copied(), blocker);
        assert!(preview.receiving_peers_can_save);
        assert_eq!(preview.ready(), blocker.is_none());
    }
}

#[test]
fn sync_preview_distinguishes_an_already_applied_revision_from_a_ready_push() {
    let current = [row(A, 12), row(B, 12)];
    let estate = Estate::new(open(report(A, &current), report(B, &current)), vec![]);
    let preview = estate.preview_config_sync(&Call::new(), &sync()).unwrap();
    assert!(preview.evidence.converged);
    assert!(!preview.ready());
    assert!(!preview.receiving_peers_can_save);

    let mut intent = sync();
    intent.writer = "edge-b".into();
    let result = intent.preview::<Problem>(|_, _| panic!("unreviewed writer reached I/O"));
    assert_eq!(result.unwrap_err().class, Class::Invalid);
}

#[test]
fn an_unqualified_writer_has_no_journalled_send() {
    let desired = [row(A, 12), row(B, 11)];
    let directory = std::env::temp_dir().join(format!("bigip-config-sync-{}", std::process::id()));
    let providers = Providers::journal(&directory).unwrap();
    let adaptor = open_with_providers(report(A, &desired), report(B, &desired), providers);
    let estate = Estate::new(adaptor.clone(), vec![]);
    let error = estate
        .apply_config_sync(&Call::new(), "apply", &sync(), true)
        .unwrap_err();
    assert_eq!(error.problem().code, "bigip.qualify.capability");
    assert!(estate.config_sync_status("apply").unwrap().is_none());
    // A push that did not go out does not hold the caches of the peers.
    for device in adaptor.devices() {
        assert_eq!(device.caches().unwrap()[0].writes, 0);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn an_unprotected_connection_never_reads_group_evidence() {
    let driver = TmshDriver::new(Connection::tmsh(Fixture(Value::Null, false)));
    let adaptor = Adaptor::open([("edge", Driver::from(driver))], Providers::in_memory()).unwrap();
    let device = adaptor.device("edge").unwrap();
    let error = device.config_sync_group(&Call::new(), GROUP).unwrap_err();
    assert_eq!(error.problem().class, Class::Integrity);
}

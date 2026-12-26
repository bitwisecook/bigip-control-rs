// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A fresh checked delete of an SNMP entry over tmsh (WB-133).
//!
//! The complete case shows the collection explicitly. An omitted collection
//! can be `Unset` in an otherwise complete text observation; do not use that
//! shape alone as proof of absence for a live test.

use std::sync::{Arc, Mutex};

use bigip_control::blocking::{Adaptor, Providers};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, ObjectRef, Problem, Read};
use bigip_object::{FieldState, Origin, Presence, Value};
use bigip_planner::Requirement;
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};
use bigip_transport_fixture::Device as Fixture;

const COMPLETE: &str =
    "sys snmp {\n communities {\n neighbour {\n access ro\n }\n }\n traps none\n users none\n}\n";
const TRUNCATED: &str = "sys snmp {\n communities {\n neighbour {\n access ro\n";
const UNREAD: &str = "sys snmp {\n communities unavailable\n traps none\n users none\n}\n";

/// The native reply is text, not an already normalised observation. The common
/// fixture gives the identity and fence reads. No command that changes the
/// device can pass through this carrier.
struct Snmp {
    text: &'static str,
    common: Fixture,
    commands: Mutex<Vec<String>>,
}

impl TmshCarrier for Snmp {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        assert!(request.input.is_none(), "unexpected tmsh input");
        assert!(!request.secret);
        let command = request.command.as_deref().expect("a read command");
        self.commands.lock().unwrap().push(command.to_owned());
        match command {
            "cd / ; list sys snmp all-properties" => Ok(TmshReply {
                stdout: self.text.into(),
                exit: Some(0),
                ..TmshReply::default()
            }),
            "show sys version" | "list /cm device recursive self-device base-mac" => {
                self.common.run(call, request)
            }
            command
                if command
                    .strip_prefix("cd / ; list ltm data-group internal /Common/")
                    .is_some_and(|tail| !tail.contains(';')) =>
            {
                self.common.run(call, request)
            }
            _ => panic!("unexpected tmsh command: {command}"),
        }
    }
}

#[test]
fn a_fresh_snmp_delete_over_tmsh_distinguishes_absent_from_unknown() {
    let call = Call::new();
    let owner = ObjectRef::new("sys/snmp", "");
    let neighbour = owner
        .clone()
        .part("sys/snmp/communities", "/Common/neighbour");
    let missing = owner
        .clone()
        .part("sys/snmp/communities", "/Common/missing");
    for text in [COMPLETE, TRUNCATED, UNREAD] {
        let fixture = Arc::new(Snmp {
            text,
            common: Fixture::with_pool("/Common/unused", &[]),
            commands: Mutex::new(Vec::new()),
        });
        let driver = TmshDriver::new(Connection::tmsh(fixture.clone()));
        let adaptor = Adaptor::open([("fixture", driver)], Providers::in_memory()).unwrap();
        let device = adaptor.device("fixture").unwrap();
        let view = device.load(&call, Read::key(owner.clone())).unwrap();
        let observed = view.observation(&owner);
        if text == COMPLETE {
            let observed = observed.expect("the complete owner is present");
            assert_eq!(observed.presence, Presence::Present);
            assert!(observed.provenance.complete);
            assert_eq!(
                observed.field("communities"),
                FieldState::Known {
                    value: Value::List(vec![Value::Text("/Common/neighbour".into())]),
                    origin: Origin::Explicit,
                }
            );
            assert!(observed.parts.values().any(|part| part.key == neighbour));
            assert!(observed.parts.values().all(|part| part.key != missing));
        } else {
            assert!(observed.is_none_or(|object| !object.provenance.complete
                || matches!(object.presence, Presence::Unknown(_))));
        }
        let mut tx = device.transaction(None);
        tx.delete(&missing);
        tx.load(&call).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.units, []);
        assert!(!preview.is_ready());
        let (class, code, restored_class, restored_code) = if text == COMPLETE {
            assert_eq!(preview.requirements, []);
            assert_eq!(preview.blockers.len(), 1, "{preview:?}");
            let blocker = &preview.blockers[0];
            assert_eq!(blocker.class, Class::NotFound);
            assert_eq!(blocker.code, "bigip.preview.absent");
            assert_eq!(blocker.operation.as_deref(), Some("adaptor.preview"));
            assert_eq!(
                blocker.target.as_deref(),
                Some(missing.to_string().as_str())
            );
            (
                Class::NotFound,
                "bigip.preview.absent",
                Class::NotFound,
                "bigip.preview.absent",
            )
        } else {
            // An unproved read is a requirement, not evidence of absence.
            assert_eq!(preview.blockers, []);
            assert_eq!(preview.requirements, [Requirement::Read(missing.clone())]);
            (
                Class::Invalid,
                "bigip.preview.requirements",
                Class::Stale,
                "bigip.preview.changed",
            )
        };
        let mut restored = device.restore(&tx.stored()).unwrap();
        let error = restored.commit(&call).unwrap_err();
        assert_eq!(error.problem().code, restored_code, "{error}");
        assert_eq!(error.problem().class, restored_class);
        assert!(restored.run().is_none());
        let error = tx.commit(&call).unwrap_err();
        assert_eq!(error.problem().code, code, "{error}");
        assert_eq!(error.problem().class, class);
        assert!(tx.run().is_none());
        assert_eq!(fixture.common.state().commits, 0);
        let commands = fixture.commands.lock().unwrap();
        let reads = commands
            .iter()
            .filter(|command| *command == "cd / ; list sys snmp all-properties")
            .count();
        assert!(reads >= 2);
        // The carrier rejects any non-read command or standard input.
        eprintln!(
            "{code}: {reads} SNMP reads, {} total read commands, zero mutation",
            commands.len()
        );
    }
}

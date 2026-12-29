// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod unproven;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions, Unit};
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_control::baseline::network_objects::{AllowService, NetworkObject, Observed, Tagging};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Problem};
use bigip_execution::{AttemptRecord, Executor, FileStore, RunState, Store};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

const READ_VLAN: &str = "cd / ; list /net vlan /Common/client all-properties";
const READ_SELF: &str = "cd / ; list /net self /Common/client-self all-properties";
const READ_ROUTE: &str = "cd / ; list /net route /Common/default all-properties";
const NO_VLAN: &str = "01020036:3: The requested VLAN (/Common/client) was not found.";
const NO_SELF: &str = "01020036:3: The requested self IP (/Common/client-self) was not found.";
const CREATE_VLAN: &str =
    "create /net vlan /Common/client interfaces add { 1.1 { tagged } 1.2 { untagged } } tag 100";
const LOCAL: &str = "02:00:00:00:00:01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Acknowledge,
    LoseAfterEffect,
    LoseBeforeEffect,
    Refuse,
    RefuseAfterEffect,
}

struct State {
    text: Option<String>,
    after: String,
    member: &'static str,
    sent: Vec<String>,
    receipt: Option<Receipt>,
}

struct Fixture {
    /// The error text for an absent object.
    missing: &'static str,
    /// The reply to a read of the folder of the object, if it is visible.
    folder: Option<&'static str>,
    read: &'static str,
    reply: Reply,
    protected: bool,
    state: Mutex<State>,
}

impl Fixture {
    fn new(read: &'static str, before: Option<&str>, after: &str, reply: Reply) -> Arc<Self> {
        Arc::new(Self {
            missing: match read {
                READ_SELF => NO_SELF,
                _ => NO_VLAN,
            },
            folder: None,
            read,
            reply,
            protected: true,
            state: Mutex::new(State {
                text: before.map(str::to_owned),
                after: after.into(),
                member: LOCAL,
                sent: vec![],
                receipt: None,
            }),
        })
    }

    fn sent(&self) -> Vec<String> {
        self.state.lock().unwrap().sent.clone()
    }
}

impl Recorder for Fixture {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.state.lock().unwrap().receipt = Some(receipt.clone());
        Ok(())
    }
}

fn failure(text: &str) -> TmshReply {
    TmshReply {
        stderr: text.into(),
        exit: Some(1),
        ..TmshReply::default()
    }
}

impl TmshCarrier for Fixture {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let as3 = bigip_transport_fixture::without_as3_tmsh;
        if let Some(reply) = request.command.as_deref().and_then(as3) {
            return Ok(reply);
        }
        assert!(self.protected, "an unprotected carrier was contacted");
        assert!(request.input.is_none() && !request.secret);
        let mut state = self.state.lock().unwrap();
        let command = request.command.as_deref().unwrap();
        let stdout = match command {
            "show sys version" => {
                "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n".into()
            }
            "list /cm device recursive self-device base-mac" => format!(
                "cm device /Common/edge {{\n self-device true\n base-mac {}\n}}\n",
                state.member
            ),
            command if command == self.read => match &state.text {
                Some(text) => text.clone(),
                None => {
                    return Ok(failure(self.missing));
                }
            },
            "cd / ; list ltm data-group internal /Common/bigip_fences all-properties" => {
                return Ok(failure(
                    "01020036:3: The requested class (/Common/bigip_fences) was not found.",
                ));
            }
            "cd / ; list sys folder /Tenant all-properties" => match self.folder {
                Some(text) => text.into(),
                None => {
                    return Ok(failure(
                        "01020036:3: The requested folder (/Tenant) was not found.",
                    ));
                }
            },
            command => {
                assert!(command.starts_with("create /net ") || command.starts_with("modify /net "));
                state.sent.push(command.into());
                if !matches!(self.reply, Reply::LoseBeforeEffect | Reply::Refuse) {
                    state.text = Some(state.after.clone());
                }
                match self.reply {
                    Reply::Acknowledge => String::new(),
                    Reply::Refuse | Reply::RefuseAfterEffect => {
                        return Ok(failure("01070712:3: the value is not valid"));
                    }
                    Reply::LoseAfterEffect | Reply::LoseBeforeEffect => {
                        return Err(Problem::new(
                            Class::Unavailable,
                            "fixture.lost-reply",
                            "lost reply",
                        )
                        .delivered(Delivery::MaybeDelivered));
                    }
                }
            }
        };
        Ok(TmshReply {
            stdout,
            exit: Some(0),
            ..TmshReply::default()
        })
    }

    fn protects_replies(&self) -> bool {
        self.protected
    }
}

fn device(fixture: &Arc<Fixture>) -> Device {
    let driver = TmshDriver::new(Connection::tmsh(fixture.clone()));
    Adaptor::open([("edge", Driver::from(driver))], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

fn vlan() -> NetworkObject {
    NetworkObject::Vlan {
        name: "/Common/client".into(),
        tag: Some(100),
        interfaces: Some(BTreeMap::from([
            ("1.1".into(), Tagging::Tagged),
            ("1.2".into(), Tagging::Untagged),
        ])),
        mtu: None,
    }
}

fn vlan_text(tag: u16) -> String {
    format!(
        "net vlan Common/client {{\n app-service none\n interfaces {{\n 1.1 {{\n app-service none\n tag-mode none\n tagged\n }}\n 1.2 {{\n app-service none\n tag-mode none\n untagged\n }}\n }}\n mtu 1500\n tag {tag}\n}}\n"
    )
}

fn self_ip(allow: AllowService) -> NetworkObject {
    NetworkObject::SelfIp {
        name: "/Common/client-self".into(),
        address: "192.0.2.10/24".into(),
        vlan: "/Common/client".into(),
        allow_service: Some(allow),
        traffic_group: None,
    }
}

fn self_text(allow: &str) -> String {
    format!(
        "net self Common/client-self {{\n address 192.0.2.10/24\n address-source from-user\n allow-service {allow}\n app-service none\n traffic-group Common/traffic-group-local-only\n vlan Common/client\n}}\n"
    )
}

fn route(gateway: &str) -> NetworkObject {
    NetworkObject::Route {
        name: "/Common/default".into(),
        network: "0.0.0.0/0".into(),
        gateway: gateway.into(),
    }
}

fn only(services: &[&str]) -> AllowService {
    AllowService::Only(services.iter().map(|&word| word.to_owned()).collect())
}

fn draft_unit(fixture: &Arc<Fixture>, object: &NetworkObject) -> Unit {
    let mut tx = device(fixture).ensure_network_object(object, None).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    preview.units_for_execution()[0].clone()
}

fn native(fixture: &Arc<Fixture>, object: &NetworkObject) -> String {
    let mut tx = device(fixture).ensure_network_object(object, None).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    preview.units[0].native.clone()
}

fn blocked(fixture: &Arc<Fixture>, object: &NetworkObject) -> Problem {
    let mut tx = device(fixture).ensure_network_object(object, None).unwrap();
    tx.load(&Call::new()).unwrap();
    tx.preview().blockers[0].clone()
}

#[test]
fn the_preview_shows_one_command_and_its_effect_and_stays_refused() {
    let fixture = Fixture::new(READ_VLAN, None, &vlan_text(100), Reply::Acknowledge);
    let call = Call::new();
    let device = device(&fixture);
    assert_eq!(
        device.network_object(&call, &vlan()).unwrap(),
        Observed::Absent
    );
    let mut tx = device.ensure_network_object(&vlan(), None).unwrap();
    assert_eq!(tx.preview().requirements.len(), 1);
    tx.load(&call).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    assert_eq!(preview.units[0].native, CREATE_VLAN);
    assert_eq!(
        preview.units[0].writes,
        ["device.network.vlan./Common/client"]
    );
    assert!(preview.units_for_execution()[0].device_wide());
    assert!(
        preview.irreversible[0]
            .message
            .contains("management connection")
    );
    tx.accept_irreversible();
    assert_eq!(
        tx.submit(&call).unwrap_err().problem().code,
        "bigip.qualify.capability"
    );
    assert_eq!(fixture.sent(), [] as [String; 0]);
}

#[test]
fn a_change_writes_only_managed_fields_that_differ() {
    let vlan_fixture = |text: &str| Fixture::new(READ_VLAN, Some(text), "", Reply::Acknowledge);
    assert_eq!(
        native(&vlan_fixture(&vlan_text(200)), &vlan()),
        "modify /net vlan /Common/client tag 100"
    );
    let empty = NetworkObject::Vlan {
        name: "/Common/client".into(),
        tag: None,
        interfaces: Some(BTreeMap::new()),
        mtu: Some(9000),
    };
    assert_eq!(
        native(&vlan_fixture(&vlan_text(200)), &empty),
        "modify /net vlan /Common/client interfaces none mtu 9000"
    );

    let self_fixture =
        |allow: &str| Fixture::new(READ_SELF, Some(&self_text(allow)), "", Reply::Acknowledge);
    assert_eq!(
        native(
            &self_fixture("{\n default\n }"),
            &self_ip(only(&["tcp:22", "tcp:443"]))
        ),
        "modify /net self /Common/client-self allow-service replace-all-with { tcp:22 tcp:443 }"
    );
    let absent = Fixture::new(READ_SELF, None, "", Reply::Acknowledge);
    assert_eq!(
        native(&absent, &self_ip(AllowService::None)),
        "create /net self /Common/client-self address 192.0.2.10/24 vlan /Common/client allow-service none"
    );

    let default =
        "net route Common/default {\n app-service none\n gw 192.0.2.1\n network default\n}\n";
    let routes = Fixture::new(READ_ROUTE, Some(default), "", Reply::Acknowledge);
    assert_eq!(
        native(&routes, &route("192.0.2.254")),
        "modify /net route /Common/default gw 192.0.2.254"
    );
}

#[test]
fn a_matching_object_needs_no_command() {
    for (read, text, object) in [
        (READ_VLAN, vlan_text(100), vlan()),
        (READ_SELF, self_text("none"), self_ip(AllowService::None)),
        (READ_SELF, self_text("all"), self_ip(AllowService::All)),
        (
            READ_SELF,
            self_text("{\n tcp:https\n tcp:ssh\n }"),
            self_ip(only(&["tcp:22", "tcp:443"])),
        ),
    ] {
        let fixture = Fixture::new(read, Some(&text), "", Reply::Acknowledge);
        let mut tx = device(&fixture)
            .ensure_network_object(&object, None)
            .unwrap();
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        assert!(preview.is_ready(), "{:?}", preview.blockers);
        assert!(preview.units.is_empty(), "{object:?}");
    }
}

#[test]
fn unusable_evidence_and_replacements_block_the_preview() {
    let at = |read, text: &str| Fixture::new(read, Some(text), "", Reply::Acknowledge);
    let incomplete = "bigip.preview.incomplete-baseline";
    for text in [
        vlan_text(200).replace(" tag 200", ""),
        vlan_text(200).replace(" tag 200", " tag 200\n tag 300"),
        vlan_text(200).replace(" untagged\n", ""),
        vlan_text(200).replacen(" app-service none\n", "", 1),
        vlan_text(200).replace("Common/client", "Common/other"),
    ] {
        // A broken stanza fails the read; a missing field blocks the plan.
        let fixture = at(READ_VLAN, &text);
        let mut tx = device(&fixture)
            .ensure_network_object(&vlan(), None)
            .unwrap();
        let code = match tx.load(&Call::new()) {
            Ok(()) => tx.preview().blockers[0].code.clone(),
            Err(error) => error.problem().code.clone(),
        };
        assert_eq!(code, incomplete, "{text}");
    }
    assert_eq!(
        blocked(
            &at(READ_SELF, &self_text("{ tcp:unlisted-name }")),
            &self_ip(AllowService::None)
        )
        .code,
        incomplete
    );
    // A change of the interfaces would lose the mode, and another change does not.
    let mode = vlan_text(200).replacen("tag-mode none", "tag-mode double", 1);
    let problem = blocked(&at(READ_VLAN, &mode), &vlan());
    assert_eq!(problem.code, incomplete);
    assert!(problem.message.contains("tag-mode"), "{problem:?}");
    let mtu = NetworkObject::Vlan {
        name: "/Common/client".into(),
        tag: None,
        interfaces: None,
        mtu: Some(1400),
    };
    assert_eq!(
        native(&at(READ_VLAN, &mode), &mtu),
        "modify /net vlan /Common/client mtu 1400"
    );
    let moved = self_text("none").replace("192.0.2.10", "192.0.2.11");
    let problem = blocked(&at(READ_SELF, &moved), &self_ip(AllowService::None));
    assert_eq!(problem.class, Class::Unsupported);
    assert!(problem.message.contains("address"));
    let owned = vlan_text(200).replacen("app-service none", "app-service Common/app/app", 1);
    assert_eq!(
        blocked(&at(READ_VLAN, &owned), &vlan()).code,
        "bigip.ownership.other"
    );
}

#[test]
fn invalid_requests_never_reach_the_device() {
    let fixture = Fixture::new("", None, "", Reply::Acknowledge);
    let device = device(&fixture);
    let vlan = |name: &str, tag, interface: &str| NetworkObject::Vlan {
        name: name.into(),
        tag: Some(tag),
        interfaces: Some(BTreeMap::from([(interface.into(), Tagging::Tagged)])),
        mtu: None,
    };
    let route = |network: &str, gateway: &str| NetworkObject::Route {
        name: "/Common/r".into(),
        network: network.into(),
        gateway: gateway.into(),
    };
    let address = |address: &str| NetworkObject::SelfIp {
        name: "/Common/s".into(),
        address: address.into(),
        vlan: "/Common/client".into(),
        allow_service: None,
        traffic_group: None,
    };
    for object in [
        vlan("client", 1, "1.1"),
        vlan("/Common/a;b", 1, "1.1"),
        vlan("/Common/../x", 1, "1.1"),
        vlan("/Common/a", 0, "1.1"),
        vlan("/Common/a", 4095, "1.1"),
        vlan("/Common/a", 1, "1.1 } quit"),
        route("10.0.0.1/8", "192.0.2.1"),
        route("10.0.0.0/33", "192.0.2.1"),
        route("10.0.0.0/8", "2001:db8::1"),
        route("default", "192.0.2.1"),
        address("192.0.2.1"),
        address("192.0.2.1/255.255.255.0"),
        self_ip(only(&["tcp:ssh"])),
        self_ip(only(&["icmp:1"])),
        self_ip(AllowService::Only(BTreeSet::new())),
    ] {
        let error = device.ensure_network_object(&object, None).err();
        assert_eq!(
            error.map(|error| error.problem().class),
            Some(Class::Invalid),
            "{object:?}"
        );
    }
    for object in [
        route("::/0", "2001:db8::1"),
        route("10.0.0.0/8", "192.0.2.1%5"),
        address("192.0.2.1%5/24"),
    ] {
        assert!(device.ensure_network_object(&object, None).is_ok());
    }
}

#[test]
fn a_changed_object_or_unprotected_carrier_sends_nothing() {
    let call = Call::new();
    let fixture = Fixture::new(READ_VLAN, None, "", Reply::Acknowledge);
    let unit = draft_unit(&fixture, &vlan());
    fixture.state.lock().unwrap().text = Some(vlan_text(300));
    assert!(matches!(
        TmshCodec::new(fixture.clone()).submit(&call, &unit, "run", "attempt", &*fixture),
        Outcome::NotCommitted {
            proof: Proof::Stale,
            ..
        }
    ));
    let open = Arc::new(Fixture {
        missing: "",
        folder: None,
        read: READ_VLAN,
        reply: Reply::Acknowledge,
        protected: false,
        state: Mutex::new(State {
            text: None,
            after: String::new(),
            member: LOCAL,
            sent: vec![],
            receipt: None,
        }),
    });
    assert!(matches!(
        TmshCodec::new(open).submit(&call, &unit, "run", "attempt", &*fixture),
        Outcome::NotCommitted { proof: Proof::NotSent, cause } if cause.code == "bigip.connection.carrier"
    ));
    // A unit whose command was altered does not match its reviewed state.
    let mut altered = unit;
    altered.steps = vec![bigip_adaptor::port::Step::Tmsh {
        command: "delete /net vlan /Common/client".into(),
    }];
    fixture.state.lock().unwrap().text = None;
    assert!(matches!(
        TmshCodec::new(fixture.clone()).submit(&call, &altered, "run", "attempt", &*fixture),
        Outcome::NotCommitted {
            proof: Proof::NotSent,
            ..
        }
    ));
    assert_eq!(fixture.sent(), [] as [String; 0]);
    assert!(fixture.state.lock().unwrap().receipt.is_none());
}

#[test]
fn a_refusal_settles_only_while_the_reviewed_state_remains() {
    let call = Call::new();
    for (reply, settled) in [(Reply::Refuse, true), (Reply::RefuseAfterEffect, false)] {
        let fixture = Fixture::new(READ_VLAN, None, &vlan_text(100), reply);
        let unit = draft_unit(&fixture, &vlan());
        let outcome =
            TmshCodec::new(fixture.clone()).submit(&call, &unit, "run", "attempt", &*fixture);
        assert_eq!(matches!(outcome, Outcome::Refused { .. }), settled);
        assert_eq!(matches!(outcome, Outcome::InDoubt { .. }), !settled);
        assert_eq!(fixture.sent().len(), 1);
    }
}

struct JournalReceipt<'a> {
    store: &'a FileStore,
    run: &'a str,
}

impl Recorder for JournalReceipt<'_> {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        let mut record = self.store.get(self.run)?.unwrap();
        record.attempts[0].receipt = Some(receipt.to_json());
        self.store.put(&record)
    }
}

#[test]
fn a_reopened_journal_settles_on_the_same_appliance_and_never_sends_again() {
    let call = Call::new();
    for (index, (reply, expected, member)) in [
        (Reply::Acknowledge, RunState::Committed, LOCAL),
        (Reply::LoseAfterEffect, RunState::Satisfied, LOCAL),
        (Reply::LoseBeforeEffect, RunState::InDoubt, LOCAL),
        (
            Reply::LoseAfterEffect,
            RunState::InDoubt,
            "02:00:00:00:00:02",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let fixture = Fixture::new(READ_VLAN, None, &vlan_text(100), reply);
        let mut tx = device(&fixture)
            .ensure_network_object(&vlan(), Some("client-vlan"))
            .unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        let edits: Vec<_> = tx.edits().cloned().collect();
        let codec = Arc::new(TmshCodec::new(fixture.clone()));
        let appliance = Appliance::new(
            "edge",
            Bound::Codec(codec.clone()),
            Some(Writes {
                source: codec.clone(),
                transactions: codec.clone(),
            }),
        );
        let path = std::env::temp_dir().join(format!(
            "bigip-network-object-{}-{index}",
            std::process::id()
        ));
        let (run, attempt) = {
            let store = FileStore::open(&path).unwrap();
            let run = Executor::new(&store, &appliance)
                .admit("client-vlan", &preview, &edits)
                .unwrap();
            let unit = &preview.units_for_execution()[0];
            let attempt = format!("{}.1", run.0);
            let mut record = store.get(&run.0).unwrap().unwrap();
            record.attempts.push(AttemptRecord {
                id: attempt.clone(),
                unit: unit.to_json(),
                receipt: None,
                revoked: false,
                index: 0,
            });
            store.put(&record).unwrap();
            // Exercise the codec without giving the fixture a live capability.
            let recorder = JournalReceipt {
                store: &store,
                run: &run.0,
            };
            codec.submit(&call, unit, &run.0, &attempt, &recorder);
            (run, attempt)
        };
        assert_eq!(fixture.sent(), [CREATE_VLAN]);
        fixture.state.lock().unwrap().member = member;

        for _ in 0..2 {
            let store = FileStore::open(&path).unwrap();
            let record = Executor::new(&store, &appliance)
                .drive(&call, &run)
                .unwrap();
            assert_eq!(record.state, expected, "{reply:?} {member}");
            if expected == RunState::Committed {
                assert_eq!(record.winner.as_deref(), Some(attempt.as_str()));
            }
        }
        assert_eq!(fixture.sent(), [CREATE_VLAN]);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn a_receipt_without_its_appliance_stays_in_doubt() {
    let call = Call::new();
    let fixture = Fixture::new(READ_VLAN, None, &vlan_text(100), Reply::Acknowledge);
    let unit = draft_unit(&fixture, &vlan());
    let codec = TmshCodec::new(fixture.clone());
    assert!(matches!(
        codec.submit(&call, &unit, "run", "attempt", &*fixture),
        Outcome::Committed { .. }
    ));
    let saved = fixture.state.lock().unwrap().receipt.clone().unwrap();
    assert_eq!(Receipt::from_json(&saved.to_json()), Some(saved.clone()));
    for receipt in [
        Receipt::DeviceStep {
            device: None,
            acknowledged: true,
            witness: None,
        },
        Receipt::Single {
            step: 1,
            sent: true,
        },
    ] {
        assert!(matches!(
            codec.resolve(&call, &unit, "run", "attempt", Some(&receipt)),
            Outcome::InDoubt { .. }
        ));
    }
    assert!(codec.revoke(&call, &unit, Some(&saved)).is_err());
    assert_eq!(fixture.sent().len(), 1);
}

/// Reads one absent object with this reply of the device.
fn absent(
    read: &'static str,
    object: &NetworkObject,
    missing: &'static str,
    folder: Option<&'static str>,
) -> Result<Observed, Problem> {
    let mut fixture = Arc::into_inner(Fixture::new(read, None, "", Reply::Acknowledge)).unwrap();
    fixture.missing = missing;
    fixture.folder = folder;
    device(&Arc::new(fixture))
        .network_object(&Call::new(), object)
        .map_err(|error| error.problem().clone())
}

/// The replies of 21.1.0.4 build 0.0.3 in LAB-30.
#[test]
fn each_reply_for_an_absent_object_shows_its_absence() {
    let self_ip = self_ip(AllowService::None);
    for (read, object, text) in [
        (READ_VLAN, &vlan(), NO_VLAN),
        (READ_SELF, &self_ip, NO_SELF),
        (
            READ_ROUTE,
            &route("192.0.2.1"),
            "route not found: /Common/default",
        ),
        (
            READ_ROUTE,
            &route("192.0.2.1"),
            "route not found: Common/default",
        ),
    ] {
        assert_eq!(absent(read, object, text, None), Ok(Observed::Absent));
    }
}

#[test]
fn a_reply_about_something_else_is_not_an_absence() {
    let route = route("192.0.2.1");
    for text in [
        "route not found: /Common/other",
        "route not found: default",
        "route not found: /Common/default or its gateway",
        "route not found:",
        "Error: route not found: /Common/default",
    ] {
        let problem = absent(READ_ROUTE, &route, text, None).unwrap_err();
        assert_eq!(problem.class, Class::Refused, "{text}");
    }
    let vlan_reply = absent(READ_VLAN, &vlan(), "route not found: /Common/client", None);
    assert_eq!(vlan_reply.unwrap_err().class, Class::Refused);
}

#[test]
fn an_absence_needs_a_folder_that_the_account_can_read() {
    const READ: &str = "cd / ; list /net route /Tenant/r all-properties";
    let route = NetworkObject::Route {
        name: "/Tenant/r".into(),
        network: "10.0.0.0/8".into(),
        gateway: "192.0.2.1".into(),
    };
    let read = |folder| absent(READ, &route, "route not found: /Tenant/r", folder);
    assert_eq!(
        read(Some("sys folder Tenant {\n device-group none\n}\n")),
        Ok(Observed::Absent)
    );
    for folder in [None, Some(""), Some("sys folder Other {\n}\n")] {
        let problem = read(folder).unwrap_err();
        assert_eq!(problem.code, "bigip.preview.incomplete-baseline");
    }
}

/// The three types in one partition.
fn objects_in(partition: &str) -> [NetworkObject; 3] {
    let name = |name: &str| format!("/{partition}/{name}");
    let mut all = [vlan(), self_ip(AllowService::None), route("192.0.2.1")];
    for object in &mut all {
        match object {
            NetworkObject::Vlan { name: path, .. } => *path = name("client"),
            NetworkObject::SelfIp { name: path, .. } => *path = name("client-self"),
            NetworkObject::Route { name: path, .. } => *path = name("default"),
        }
    }
    all
}

/// The operation of a step has the type before the name of the object, such as
/// `/self/Common/client-self`.
#[test]
fn a_role_applies_to_the_partition_of_the_object_and_not_to_its_type() {
    use bigip_adaptor::access::{Access, AccountRef, LoginShell, Partition};
    use bigip_planner::baseline::step::DeviceStep as _;

    let unit = |object: &NetworkObject| {
        let mut unit = draft_unit(
            &Fixture::new(READ_VLAN, None, "", Reply::Acknowledge),
            &vlan(),
        );
        unit.key = object.key();
        unit.operations[0].target = object.key();
        unit
    };
    let check = |role: &str, scope: &str, object: &NetworkObject| {
        let account = AccountRef {
            name: "operator".into(),
            authority: "edge".into(),
        };
        let roles = BTreeMap::from([(Partition::named(scope), role.into())]);
        let access = Access::new(account, LoginShell::Tmsh, roles);
        access.grants.check_unit(&unit(object))
    };
    for partition in ["Common", "tenant-a"] {
        for object in &objects_in(partition) {
            assert_eq!(unit(object).partition(), partition);
            assert_eq!(check("admin", "all-partitions", object), Ok(()));
            assert_eq!(check("resource-admin", "all-partitions", object), Ok(()));
            assert_eq!(check("admin", partition, object), Ok(()));
            let other = check("admin", "tenant-b", object).unwrap_err();
            assert_eq!(other.class, Class::Denied);
            assert!(
                other.message.contains(&format!("partition {partition}")),
                "{}",
                other.message
            );
            let manager = check("manager", partition, object).unwrap_err();
            assert_eq!(manager.code, "bigip.access.not-in-role");
            assert!(manager.message.contains(partition), "{}", manager.message);

            let unknown = check("web-application-security-editor", "all-partitions", object);
            let unknown = unknown.unwrap_err();
            assert_eq!(unknown.code, "bigip.access.not-in-role");
            assert!(unknown.message.contains("web-application-security-editor"));
        }
    }
}

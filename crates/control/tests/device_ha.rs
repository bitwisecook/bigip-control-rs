// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Trust removal, device-group, failover and traffic-group steps against one fixture device.

mod unproven;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions as _, Unit};
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_control::baseline::device_groups::{EnsureGroup, GroupKind, GroupStep};
use bigip_control::baseline::failover::{FailoverStep, Mode};
use bigip_control::baseline::traffic_groups::{EnsureTrafficGroup, TrafficGroupStep};
use bigip_control::baseline::trust::{Authority, RemovePeer};
use bigip_control::blocking::{Adaptor, Device, Drivers, Providers, Transaction};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Problem};
use bigip_execution::{AttemptRecord, Executor, FileStore, RunState, Store};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

const A: &str = "/Common/a.example";
const B: &str = "/Common/b.example";
const PAIR: &str = "/Common/pair";
const TG: &str = "/Common/traffic-group-1";
const APP: &str = "/Common/tg-app";
const LOCAL: &str = "02:00:00:00:00:01";
const REMOVE: &str = "run /cm remove-from-trust ca-device device-name b.example";
/// The error output of a removal that worked on 21.1.0.4 (LAB-70).
const WARNING: &str =
    "[api-status-warning] cm/remove-from-trust, properties : deprecated : ca-device\n";
const STANDBY: &str =
    "run /sys failover standby traffic-group /Common/traffic-group-1 device /Common/b.example";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Acknowledge,
    /// The command is accepted, and the effect comes later.
    AcknowledgeEarly,
    LoseAfterEffect,
    LoseBeforeEffect,
    /// A role that can read and cannot write.
    Deny,
    DenyAfterEffect,
}

#[derive(Clone)]
struct Group {
    kind: &'static str,
    members: BTreeSet<String>,
    auto_sync: bool,
    network_failover: bool,
    extra: &'static str,
}

/// A floating traffic group, in the words of the device.
#[derive(Clone)]
struct Floating {
    order: String,
    method: &'static str,
    failback: String,
    time: String,
    load: String,
    owner: &'static str,
}

impl Default for Floating {
    fn default() -> Self {
        Self {
            order: "none".into(),
            method: "ha-order",
            failback: "false".into(),
            time: "60".into(),
            load: "1".into(),
            owner: "none",
        }
    }
}

struct State {
    /// The management address of each trusted peer.
    peers: BTreeMap<String, String>,
    groups: BTreeMap<String, Group>,
    mode: &'static str,
    traffic: BTreeMap<String, &'static str>,
    floating: BTreeMap<String, Floating>,
    /// Text that replaces the reply to one read.
    replace: Option<(&'static str, String)>,
    member: &'static str,
    late: Option<String>,
    sent: Vec<String>,
    receipts: Vec<Receipt>,
}

struct Fixture {
    reply: Reply,
    state: Mutex<State>,
}

fn names(all: &[&str]) -> BTreeSet<String> {
    all.iter().map(|&name| name.into()).collect()
}

impl State {
    fn apply(&mut self, command: &str) {
        let words: Vec<_> = command.split_whitespace().collect();
        match words.as_slice() {
            ["run", "/cm", "remove-from-trust", _, "device-name", name] => {
                self.peers.remove(&format!("/Common/{name}"));
            }
            ["delete", "/cm", "device-group", name] => {
                self.groups.remove(*name);
            }
            [
                verb @ ("create" | "modify"),
                "/cm",
                "device-group",
                name,
                rest @ ..,
            ] => {
                let mut group = match *verb {
                    "create" => Group {
                        kind: "sync-only",
                        members: BTreeSet::new(),
                        auto_sync: false,
                        network_failover: false,
                        extra: "",
                    },
                    _ => self.groups[*name].clone(),
                };
                let mut rest = rest.iter();
                while let Some(field) = rest.next() {
                    match (*field, *rest.next().unwrap()) {
                        ("type", "sync-failover") => group.kind = "sync-failover",
                        ("type", "sync-only") | ("full-load-on-sync", "false") => {}
                        ("devices", "none") => group.members.clear(),
                        ("devices", "add" | "replace-all-with") => {
                            assert_eq!(rest.next(), Some(&"{"));
                            group.members = rest
                                .by_ref()
                                .take_while(|word| **word != "}")
                                .map(|&word| word.to_owned())
                                .collect();
                        }
                        ("auto-sync", word) => group.auto_sync = word == "enabled",
                        ("network-failover", word) => group.network_failover = word == "enabled",
                        other => panic!("unexpected setting {other:?}"),
                    }
                }
                self.groups.insert((*name).into(), group);
            }
            [
                "run",
                "/sys",
                "failover",
                "standby",
                "traffic-group",
                _,
                "device",
                device,
            ] => {
                for (name, state) in &mut self.traffic {
                    *state = if name == device { "active" } else { "standby" };
                }
                self.mode = "standby";
            }
            ["run", "/sys", "failover", "offline", "persist"] => {
                self.mode = "forced_offline";
                for (name, state) in &mut self.traffic {
                    *state = if name == A {
                        "forced-offline"
                    } else {
                        "active"
                    };
                }
            }
            ["run", "/sys", "failover", "online"] => self.mode = "standby",
            _ => self.apply_floating(&words),
        }
    }

    fn apply_floating(&mut self, words: &[&str]) {
        match words {
            ["delete", "/cm", "traffic-group", name] => {
                self.floating.remove(*name);
            }
            [
                verb @ ("create" | "modify"),
                "/cm",
                "traffic-group",
                name,
                rest @ ..,
            ] => {
                let mut group = match *verb {
                    "create" => Floating::default(),
                    _ => self.floating[*name].clone(),
                };
                let mut rest = rest.iter();
                while let Some(field) = rest.next() {
                    let mut value = (*rest.next().unwrap()).to_owned();
                    if value == "{" {
                        for word in rest.by_ref().take_while(|word| **word != "}") {
                            value = format!("{value} {}", &word[1..]);
                        }
                        value.push_str(" }");
                    }
                    match *field {
                        "ha-order" => group.order = value,
                        "auto-failback-enabled" => group.failback = value,
                        "auto-failback-time" => group.time = value,
                        "ha-load-factor" => group.load = value,
                        other => panic!("unexpected setting {other}"),
                    }
                }
                self.floating.insert((*name).into(), group);
            }
            _ => panic!("unexpected command {words:?}"),
        }
    }

    fn read(&self, command: &str) -> Option<String> {
        if let Some((read, text)) = &self.replace
            && *read == command
        {
            return Some(text.clone());
        }
        let on = |value| if value { "enabled" } else { "disabled" };
        Some(match command {
            "show sys version" => {
                "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n".into()
            }
            "list /cm device recursive self-device base-mac" => format!(
                "cm device {A} {{\n self-device true\n base-mac {}\n}}\n",
                self.member
            ),
            DEVICES => {
                let peers: Vec<_> = self
                    .peers
                    .iter()
                    .map(|(name, address)| {
                        format!(
                            "cm device {} {{\n management-ip {address}\n self-device false\n}}\n",
                            &name[1..]
                        )
                    })
                    .collect();
                format!(
                    "cm device Common/a.example {{\n management-ip 192.0.2.1\n self-device true\n}}\n{}",
                    peers.concat()
                )
            }
            DOMAIN => format!(
                "cm trust-domain Common/Root {{\n ca-devices {{ {A} {} }}\n non-ca-devices none\n}}\n",
                self.peers.keys().cloned().collect::<Vec<_>>().join(" ")
            ),
            GROUPS => {
                let mut out = format!(
                    "cm device-group Common/device_trust_group {{\n app-service none\n auto-sync enabled\n devices {{\n {A} {{ }}\n {B} {{ }}\n }}\n hidden true\n network-failover disabled\n type sync-only\n}}\n"
                );
                for (name, group) in &self.groups {
                    let members: Vec<_> = group
                        .members
                        .iter()
                        .map(|name| {
                            format!("  {} {{\n   set-sync-leader false\n  }}\n", &name[1..])
                        })
                        .collect();
                    let members = if members.is_empty() {
                        "none".into()
                    } else {
                        format!("{{\n{} }}", members.concat())
                    };
                    let owner = if group.extra.contains("app-service") {
                        ""
                    } else {
                        " app-service none\n"
                    };
                    write!(out,
                        "cm device-group {} {{\n{owner} auto-sync {}\n devices {members}\n full-load-on-sync false\n network-failover {}\n type {}\n{}}}\n",
                        &name[1..],
                        on(group.auto_sync),
                        on(group.network_failover),
                        group.kind,
                        group.extra,
                    ).unwrap();
                }
                out
            }
            FLOATING => {
                let local = "cm traffic-group Common/traffic-group-local-only {\n app-service none\n ha-order none\n is-floating false\n}\n";
                let each = self.floating.iter().map(|(name, group)| {
                    format!(
                        "cm traffic-group {} {{\n app-service {}\n auto-failback-enabled {}\n auto-failback-time {}\n failover-method {}\n ha-group none\n ha-load-factor {}\n ha-order {}\n is-floating true\n mac none\n monitor {{\n  ha-group none\n }}\n unit-id 1\n}}\n",
                        &name[1..], group.owner, group.failback, group.time, group.method, group.load, group.order,
                    )
                });
                each.collect::<String>() + local
            }
            "show /sys failover" => format!("Failover {} for 1d 02:03:04\n", self.mode),
            TRAFFIC => {
                let rows: Vec<_> = self
                    .traffic
                    .iter()
                    .map(|(name, state)| {
                        format!(
                            "cm traffic-group {TG}:{name} {{\n device-name {name}\n failover-state {state}\n traffic-group {TG}\n}}\n"
                        )
                    })
                    .collect();
                format!(
                    "{}cm traffic-group /Common/traffic-group-local-only:- {{\n failover-state -\n traffic-group /Common/traffic-group-local-only\n}}\n",
                    rows.concat()
                )
            }
            _ => return None,
        })
    }
}

const DEVICES: &str = "cd / ; list /cm device recursive self-device management-ip";
const DOMAIN: &str = "cd / ; list /cm trust-domain Common/Root ca-devices non-ca-devices";
const GROUPS: &str = "cd / ; list /cm device-group recursive all-properties";
const FLOATING: &str = "cd / ; list /cm traffic-group recursive all-properties";
const TRAFFIC: &str = "cd / ; show cm traffic-group recursive field-fmt";

impl TmshCarrier for Fixture {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        assert!(request.input.is_none() && !request.secret);
        let mut state = self.state.lock().unwrap();
        let command = request.command.as_deref().unwrap();
        let mut stderr = "";
        let stdout = if let Some(text) = state.read(command) {
            text
        } else {
            state.sent.push(command.into());
            match self.reply {
                Reply::AcknowledgeEarly => state.late = Some(command.into()),
                Reply::LoseBeforeEffect | Reply::Deny => {}
                _ => state.apply(command),
            }
            match self.reply {
                Reply::Acknowledge | Reply::AcknowledgeEarly => {
                    if command == REMOVE {
                        stderr = WARNING;
                    }
                    String::new()
                }
                Reply::LoseAfterEffect | Reply::LoseBeforeEffect => {
                    return Err(Problem::new(
                        Class::Unavailable,
                        "fixture.lost-reply",
                        "lost reply",
                    )
                    .delivered(Delivery::MaybeDelivered));
                }
                Reply::Deny | Reply::DenyAfterEffect => {
                    return Ok(TmshReply {
                        stderr: "01070822:3: Access Denied: the user cannot run this command"
                            .into(),
                        exit: Some(1),
                        ..TmshReply::default()
                    });
                }
            }
        };
        Ok(TmshReply {
            stdout,
            stderr: stderr.into(),
            exit: Some(0),
        })
    }

    fn protects_replies(&self) -> bool {
        true
    }
}

impl Recorder for Fixture {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.state.lock().unwrap().receipts.push(receipt.clone());
        Ok(())
    }
}

/// A pair in one trust domain, with `a.example` active and no device group.
fn fixture(reply: Reply) -> Arc<Fixture> {
    Arc::new(Fixture {
        reply,
        state: Mutex::new(State {
            peers: BTreeMap::from([(B.into(), "192.0.2.2".into())]),
            groups: BTreeMap::new(),
            mode: "active",
            traffic: BTreeMap::from([(A.into(), "active"), (B.into(), "standby")]),
            floating: BTreeMap::from([(TG.into(), Floating::default())]),
            replace: None,
            member: LOCAL,
            late: None,
            sent: vec![],
            receipts: vec![],
        }),
    })
}

impl Fixture {
    fn edit(self: &Arc<Self>, change: impl FnOnce(&mut State)) -> &Arc<Self> {
        change(&mut self.state.lock().unwrap());
        self
    }

    fn sent(&self) -> Vec<String> {
        self.state.lock().unwrap().sent.clone()
    }
}

fn device(fixture: &Arc<Fixture>) -> Device {
    let driver = TmshDriver::new(Connection::tmsh(fixture.clone()));
    Adaptor::open([("edge", Drivers::from(driver))], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

#[derive(Clone, Debug)]
enum Request {
    Trust(RemovePeer),
    Group(GroupStep),
    Failover(FailoverStep),
    Traffic(TrafficGroupStep),
}

fn draft(
    fixture: &Arc<Fixture>,
    request: &Request,
    id: Option<&str>,
) -> Result<Transaction, bigip_control::Error> {
    let device = device(fixture);
    match request {
        Request::Trust(peer) => device.remove_trusted_peer(peer, id),
        Request::Group(step) => device.change_device_group(step, id),
        Request::Failover(step) => device.change_failover(step, id),
        Request::Traffic(step) => device.change_traffic_group(step, id),
    }
}

fn loaded(fixture: &Arc<Fixture>, request: &Request) -> Transaction {
    let mut tx = draft(fixture, request, None).unwrap();
    tx.load(&Call::new()).unwrap();
    tx
}

fn unit(fixture: &Arc<Fixture>, request: &Request) -> Unit {
    let preview = loaded(fixture, request).preview();
    unproven::check(&preview);
    preview.units_for_execution()[0].clone()
}

fn blocker(fixture: &Arc<Fixture>, request: &Request) -> Problem {
    loaded(fixture, request).preview().blockers[0].clone()
}

fn satisfied(fixture: &Arc<Fixture>, request: &Request) -> bool {
    let preview = loaded(fixture, request).preview();
    preview.is_ready() && preview.units.is_empty()
}

fn peer() -> RemovePeer {
    RemovePeer {
        name: B.into(),
        address: "192.0.2.2".into(),
        authority: Authority::Certificate,
    }
}

fn pair(members: &[&str]) -> EnsureGroup {
    EnsureGroup {
        name: PAIR.into(),
        kind: GroupKind::SyncFailover,
        members: names(members),
        auto_sync: Some(false),
        full_load_on_sync: None,
        network_failover: Some(true),
    }
}

fn group(kind: &'static str, members: &[&str]) -> Group {
    Group {
        kind,
        members: names(members),
        auto_sync: false,
        network_failover: true,
        extra: "",
    }
}

fn ensure(group: EnsureGroup) -> Request {
    Request::Group(GroupStep::Ensure(group))
}

fn remove() -> Request {
    Request::Group(GroupStep::Remove { name: PAIR.into() })
}

fn standby(device: &str) -> Request {
    Request::Failover(FailoverStep::Standby {
        traffic_group: TG.into(),
        device: device.into(),
    })
}

fn floating(name: &str, order: &[&str]) -> EnsureTrafficGroup {
    EnsureTrafficGroup {
        name: name.into(),
        ha_order: Some(order.iter().map(|&name| name.into()).collect()),
        auto_failback: None,
        auto_failback_time: None,
        ha_load_factor: None,
    }
}

fn traffic(group: EnsureTrafficGroup) -> Request {
    Request::Traffic(TrafficGroupStep::Ensure(group))
}

fn remove_traffic(name: &str) -> Request {
    Request::Traffic(TrafficGroupStep::Remove { name: name.into() })
}

/// Puts both devices in a failover group, which a traffic group needs.
fn paired(state: &mut State) {
    state
        .groups
        .insert(PAIR.into(), group("sync-failover", &[A, B]));
}

/// A request, the change to the state it needs, its command and its operation.
type Case = (Request, fn(&mut State), &'static str, &'static str);

/// One request of each operation.
fn cases() -> Vec<Case> {
    vec![
        (Request::Trust(peer()), |_| {}, REMOVE, "remove-peer"),
        (
            ensure(pair(&[A, B])),
            |_| {},
            "create /cm device-group /Common/pair type sync-failover devices add { /Common/a.example /Common/b.example } auto-sync disabled network-failover enabled",
            "ensure-group",
        ),
        (
            ensure(pair(&[A])),
            |state| {
                state
                    .groups
                    .insert(PAIR.into(), group("sync-failover", &[A, B]));
            },
            "modify /cm device-group /Common/pair devices replace-all-with { /Common/a.example }",
            "ensure-group",
        ),
        (
            remove(),
            |state| {
                state
                    .groups
                    .insert(PAIR.into(), group("sync-failover", &[]));
            },
            "delete /cm device-group /Common/pair",
            "remove-group",
        ),
        (standby(B), |_| {}, STANDBY, "standby"),
        (
            Request::Failover(FailoverStep::Offline),
            |_| {},
            "run /sys failover offline persist",
            "offline",
        ),
        (
            Request::Failover(FailoverStep::Online),
            |state| state.mode = "forced_offline",
            "run /sys failover online",
            "online",
        ),
        (
            traffic(EnsureTrafficGroup {
                auto_failback: Some(true),
                auto_failback_time: Some(30),
                ha_load_factor: Some(2),
                ..floating(APP, &[B, A])
            }),
            paired,
            "create /cm traffic-group /Common/tg-app ha-order { /Common/b.example /Common/a.example } auto-failback-enabled true auto-failback-time 30 ha-load-factor 2",
            "ensure-traffic-group",
        ),
        (
            traffic(floating(APP, &[A, B])),
            |state| {
                paired(state);
                let order = "{ Common/b.example Common/a.example }".into();
                let group = Floating {
                    order,
                    ..Floating::default()
                };
                state.floating.insert(APP.into(), group);
            },
            "modify /cm traffic-group /Common/tg-app ha-order { /Common/a.example /Common/b.example }",
            "ensure-traffic-group",
        ),
        (
            remove_traffic(APP),
            |state| {
                paired(state);
                state.floating.insert(APP.into(), Floating::default());
            },
            "delete /cm traffic-group /Common/tg-app",
            "remove-traffic-group",
        ),
    ]
}

#[test]
fn a_preview_names_each_affected_device_and_the_write_stays_refused() {
    let call = Call::new();
    for (request, prepare, command, operation) in cases() {
        let fixture = fixture(Reply::Acknowledge);
        fixture.edit(prepare);
        let mut tx = loaded(&fixture, &request);
        let preview = tx.preview();
        unproven::check(&preview);
        assert_eq!(preview.units[0].native, command);
        let unit = &preview.units_for_execution()[0];
        assert!(unit.device_wide());
        assert_eq!(unit.needs[0].operation, operation);
        let effect = &preview.irreversible[0].message;
        assert!(effect.contains(A), "{effect}");
        let alone = matches!(request, Request::Failover(FailoverStep::Online));
        assert_eq!(effect.contains(B), !alone, "{effect}");
        tx.accept_irreversible();
        assert_eq!(
            tx.submit(&call).unwrap_err().problem().code,
            "bigip.qualify.capability"
        );
        assert_eq!(fixture.sent(), [] as [String; 0]);
    }
}

#[test]
fn a_step_goes_once_and_then_needs_nothing() {
    for (request, prepare, command, _) in cases() {
        let fixture = fixture(Reply::Acknowledge);
        let unit = unit(fixture.edit(prepare), &request);
        let outcome = TmshCodec::new(fixture.clone()).submit(
            &Call::new(),
            &unit,
            "run",
            "attempt",
            &*fixture,
        );
        assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
        assert!(satisfied(&fixture, &request), "{request:?}");
        assert_eq!(fixture.sent(), [command]);
    }
}

#[test]
fn a_role_without_rights_is_refused_only_while_the_state_remains() {
    for (reply, settled) in [(Reply::Deny, true), (Reply::DenyAfterEffect, false)] {
        for (request, prepare, command, _) in cases() {
            let fixture = fixture(reply);
            let unit = unit(fixture.edit(prepare), &request);
            let outcome = TmshCodec::new(fixture.clone()).submit(
                &Call::new(),
                &unit,
                "run",
                "attempt",
                &*fixture,
            );
            assert_eq!(matches!(outcome, Outcome::Refused { .. }), settled);
            assert_eq!(matches!(outcome, Outcome::InDoubt { .. }), !settled);
            if let Outcome::Refused { problem, .. } = outcome {
                assert!(
                    problem
                        .native
                        .text
                        .as_deref()
                        .is_some_and(|text| text.contains("Access Denied")),
                    "{problem:?}"
                );
            }
            assert_eq!(fixture.sent(), [command]);
        }
    }
}

#[test]
fn a_second_writer_after_the_preview_stops_the_send() {
    let second: [fn(&mut State); 10] = [
        |state| {
            state
                .groups
                .insert(PAIR.into(), group("sync-failover", &[A, B]));
        },
        |state| {
            state
                .groups
                .insert("/Common/other".into(), group("sync-failover", &[B]));
        },
        |state| state.groups.get_mut(PAIR).unwrap().auto_sync = true,
        |state| state.groups.get_mut(PAIR).unwrap().members = names(&[B]),
        |state| {
            state.traffic = BTreeMap::from([(A.into(), "standby"), (B.into(), "active")]);
        },
        |state| {
            state.traffic.insert(B.into(), "offline");
        },
        |state| state.mode = "standby",
        |state| {
            state.floating.insert(APP.into(), Floating::default());
        },
        |state| state.floating.get_mut(APP).unwrap().order = "{ Common/a.example }".into(),
        |state| state.floating.get_mut(TG).unwrap().load = "5".into(),
    ];
    for ((request, prepare, _, _), change) in cases().into_iter().zip(second) {
        let fixture = fixture(Reply::Acknowledge);
        let unit = unit(fixture.edit(prepare), &request);
        fixture.edit(change);
        let outcome = TmshCodec::new(fixture.clone()).submit(
            &Call::new(),
            &unit,
            "run",
            "attempt",
            &*fixture,
        );
        assert!(
            matches!(
                outcome,
                Outcome::NotCommitted {
                    proof: Proof::Stale,
                    ..
                }
            ),
            "{request:?} {outcome:?}"
        );
        assert_eq!(fixture.sent(), [] as [String; 0]);
        assert_eq!(fixture.state.lock().unwrap().receipts, []);
    }
}

#[test]
fn trust_removal_refuses_another_device_and_a_group_member() {
    let base = || fixture(Reply::Acknowledge);
    let request = |edit: fn(&mut RemovePeer)| {
        let mut peer = peer();
        edit(&mut peer);
        Request::Trust(peer)
    };
    let exists = "bigip.preview.exists";
    for conflict in [
        request(|peer| peer.address = "192.0.2.9".into()),
        request(|peer| peer.authority = Authority::Subordinate),
    ] {
        assert_eq!(blocker(&base(), &conflict).code, exists);
    }
    assert_eq!(
        blocker(&base(), &request(|peer| peer.name = A.into())).code,
        "bigip.preview.path"
    );
    for kind in ["sync-failover", "sync-only"] {
        let fixture = base();
        fixture.edit(|state| {
            state.groups.insert(PAIR.into(), group(kind, &[A, B]));
        });
        let problem = blocker(&fixture, &Request::Trust(peer()));
        assert_eq!(problem.code, exists);
        assert!(problem.message.contains(PAIR));
    }
    // A cut or missing list gives no evidence that the peer is in no group.
    for text in ["", "cm device-group Common/pair {\n devices none\n}\n"] {
        let fixture = base();
        fixture.edit(|state| state.replace = Some((GROUPS, text.into())));
        assert_eq!(
            blocker(&fixture, &Request::Trust(peer())).code,
            "bigip.preview.incomplete-baseline"
        );
    }
    // The trust domain forgot the peer, but its device record remains.
    let fixture = base();
    fixture.edit(|state| {
        state.replace = Some((
            DOMAIN,
            format!(
                "cm trust-domain Common/Root {{\n ca-devices {{ {A} }}\n non-ca-devices none\n}}\n"
            ),
        ));
    });
    assert_eq!(
        blocker(&fixture, &Request::Trust(peer())).code,
        "bigip.preview.incomplete-baseline"
    );
    let fixture = base();
    fixture.edit(|state| state.peers.clear());
    assert!(satisfied(&fixture, &Request::Trust(peer())));
}

#[test]
fn a_third_device_is_named_as_affected_by_a_trust_removal() {
    let fixture = fixture(Reply::Acknowledge);
    fixture.edit(|state| {
        state
            .peers
            .insert("/Common/c.example".into(), "192.0.2.3".into());
    });
    let preview = loaded(&fixture, &Request::Trust(peer())).preview();
    assert!(
        preview.irreversible[0]
            .message
            .contains("/Common/c.example")
    );
}

#[test]
fn a_device_group_refuses_strangers_shared_failover_and_other_owners() {
    let with = |name: &'static str, found: Group| {
        let fixture = fixture(Reply::Acknowledge);
        fixture.edit(|state| {
            state.groups.insert(name.into(), found);
        });
        fixture
    };
    let code = |fixture: &Arc<Fixture>, request: &Request| blocker(fixture, request).code;
    let exists = "bigip.preview.exists";
    let wanted = ensure(pair(&[A, B]));

    let stranger = ensure(pair(&[A, "/Common/c.example"]));
    assert_eq!(code(&fixture(Reply::Acknowledge), &stranger), exists);
    let other = with("/Common/other", group("sync-failover", &[B]));
    assert_eq!(code(&other, &wanted), exists);
    let sync_only = with("/Common/other", group("sync-only", &[A, B]));
    unit(&sync_only, &wanted);

    assert_eq!(
        code(&with(PAIR, group("sync-only", &[A, B])), &wanted),
        "bigip.preview.opaque"
    );
    for (extra, expected) in [
        (" hidden true\n", "bigip.ownership.other"),
        (
            " app-service /Common/app.app/app\n",
            "bigip.ownership.other",
        ),
        (
            " app-service none\n app-service none\n",
            "bigip.preview.incomplete-baseline",
        ),
    ] {
        let found = with(
            PAIR,
            Group {
                extra,
                ..group("sync-failover", &[])
            },
        );
        assert_eq!(code(&found, &wanted), expected, "{extra}");
        assert_eq!(code(&found, &remove()), expected, "{extra}");
    }
    let full = with(PAIR, group("sync-failover", &[A, B]));
    assert_eq!(code(&full, &remove()), exists);
    assert!(satisfied(&fixture(Reply::Acknowledge), &remove()));
}

#[test]
fn a_failover_needs_a_standby_device_that_can_serve() {
    let traffic = |a: &'static str, b: &'static str| {
        let fixture = fixture(Reply::Acknowledge);
        fixture.edit(|state| {
            state.traffic = BTreeMap::from([(A.into(), a), (B.into(), b)]);
        });
        fixture
    };
    let offline = Request::Failover(FailoverStep::Offline);
    let incomplete = "bigip.preview.incomplete-baseline";
    let exists = "bigip.preview.exists";
    for (a, b, move_, leave) in [
        ("active", "offline", incomplete, Some(exists)),
        ("active", "active", incomplete, Some(exists)),
        ("unknown", "standby", incomplete, Some(incomplete)),
        ("standby", "standby", incomplete, None),
    ] {
        let fixture = traffic(a, b);
        assert_eq!(blocker(&fixture, &standby(B)).code, move_, "{a} {b}");
        match leave {
            Some(code) => assert_eq!(blocker(&fixture, &offline).code, code, "{a} {b}"),
            None => drop(unit(&fixture, &offline)),
        }
    }
    let away = traffic("standby", "active");
    assert!(satisfied(&away, &standby(B)));
    let problem = blocker(&away, &standby(A));
    assert_eq!(problem.code, exists);
    assert!(problem.message.contains("run the step on that device"));
    assert_eq!(
        blocker(&fixture(Reply::Acknowledge), &standby("/Common/c.example")).code,
        exists
    );

    let odd = fixture(Reply::Acknowledge);
    odd.edit(|state| state.mode = "offline");
    for step in [FailoverStep::Offline, FailoverStep::Online] {
        assert_eq!(blocker(&odd, &Request::Failover(step)).code, incomplete);
    }
    let state = device(&odd).failover_state(&Call::new()).unwrap();
    assert_eq!(state.mode, None);
    odd.edit(|state| state.mode = "forced_offline");
    let state = device(&odd).failover_state(&Call::new()).unwrap();
    assert_eq!(state.mode, Some(Mode::ForcedOffline));
    // The group that never moves is not part of the state.
    assert_eq!(state.traffic_groups.keys().collect::<Vec<_>>(), [TG]);
}

#[test]
fn a_traffic_group_needs_a_failover_group_with_each_device_of_its_order() {
    let with = |change: fn(&mut State)| {
        let fixture = fixture(Reply::Acknowledge);
        fixture.edit(paired).edit(change);
        fixture
    };
    let code = |fixture: &Arc<Fixture>, request: &Request| blocker(fixture, request).code;
    let exists = "bigip.preview.exists";
    let incomplete = "bigip.preview.incomplete-baseline";
    let wanted = traffic(floating(TG, &[A]));

    // No failover group, or only a group that synchronises.
    assert_eq!(code(&fixture(Reply::Acknowledge), &wanted), exists);
    let sync_only = with(|state| {
        state
            .groups
            .insert(PAIR.into(), group("sync-only", &[A, B]));
    });
    assert_eq!(code(&sync_only, &wanted), exists);
    let stranger = traffic(floating(TG, &[A, "/Common/c.example"]));
    assert_eq!(code(&with(|_| {}), &stranger), exists);

    // A failback goes to the first device, so there must be one.
    let failback = |order: &[&str]| {
        traffic(EnsureTrafficGroup {
            auto_failback: Some(true),
            ..floating(TG, order)
        })
    };
    assert_eq!(code(&with(|_| {}), &failback(&[])), exists);
    unit(&with(|_| {}), &failback(&[A]));
    let emptied = with(|state| {
        let group = state.floating.get_mut(TG).unwrap();
        group.order = "{ Common/a.example }".into();
        group.failback = "true".into();
    });
    assert_eq!(code(&emptied, &traffic(floating(TG, &[]))), exists);

    let score = with(|state| state.floating.get_mut(TG).unwrap().method = "ha-score");
    assert_eq!(code(&score, &wanted), "bigip.preview.opaque");
    let owned = with(|state| state.floating.get_mut(TG).unwrap().owner = "/Common/app.app/app");
    assert_eq!(code(&owned, &wanted), "bigip.ownership.other");

    // The preview shows a new order, and the same one needs no command.
    let ordered = with(|state| {
        state.floating.get_mut(TG).unwrap().order = "{ Common/a.example Common/b.example }".into();
    });
    assert!(satisfied(&ordered, &traffic(floating(TG, &[A, B]))));
    unit(&ordered, &traffic(floating(TG, &[B, A])));
    assert!(satisfied(&ordered, &remove_traffic(APP)));

    // A cut list, and a value that the reader does not know.
    let cut = with(|state| {
        let text = "cm traffic-group Common/tg {\n is-floating true\n}\n";
        state.replace = Some((FLOATING, text.into()));
    });
    let read = device(&cut).traffic_groups(&Call::new());
    assert_eq!(read.unwrap_err().problem().code, incomplete);
    let odd = with(|state| state.floating.get_mut(TG).unwrap().load = "many".into());
    let load = EnsureTrafficGroup {
        ha_order: None,
        ha_load_factor: Some(2),
        ..floating(TG, &[])
    };
    assert_eq!(code(&odd, &traffic(load)), incomplete);

    let state = device(&ordered).traffic_groups(&Call::new()).unwrap();
    assert_eq!(state.members, names(&[A, B]));
    assert_eq!(state.groups.keys().collect::<Vec<_>>(), [TG]);
}

#[test]
fn invalid_requests_never_reach_the_device() {
    let named = |name: &str| EnsureGroup {
        name: name.into(),
        ..pair(&[A])
    };
    let mut requests = vec![
        ensure(pair(&["b.example"])),
        ensure(pair(&["/Common/b } quit"])),
        ensure(EnsureGroup {
            kind: GroupKind::SyncOnly,
            ..pair(&[A])
        }),
        standby("b.example"),
        standby("/Common/b;quit"),
        Request::Trust(RemovePeer {
            name: "/Common/b quit".into(),
            ..peer()
        }),
        Request::Trust(RemovePeer {
            address: "b.example".into(),
            ..peer()
        }),
    ];
    for name in [
        "pair",
        "/Common/a;b",
        "/Common/device_trust_group",
        "/Common/gtm",
        "/Common/datasync-global-dg",
    ] {
        requests.push(ensure(named(name)));
        requests.push(Request::Group(GroupStep::Remove { name: name.into() }));
    }
    let local_only = "/Common/traffic-group-local-only";
    requests.extend([
        traffic(floating("tg", &[])),
        traffic(floating(local_only, &[A])),
        traffic(floating(APP, &[A, A])),
        traffic(floating(APP, &["/Common/b } quit"])),
        traffic(EnsureTrafficGroup {
            auto_failback_time: Some(301),
            ..floating(APP, &[A])
        }),
        traffic(EnsureTrafficGroup {
            ha_load_factor: Some(0),
            ..floating(APP, &[A])
        }),
        remove_traffic(local_only),
        remove_traffic(TG),
    ]);
    let fixture = fixture(Reply::Acknowledge);
    for request in requests {
        let error = draft(&fixture, &request, None).err();
        assert_eq!(
            error.map(|error| error.problem().class),
            Some(Class::Invalid),
            "{request:?}"
        );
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

/// Submits once, then reopens the journal twice and gives the settled states.
fn recover(
    name: &str,
    fixture: &Arc<Fixture>,
    request: &Request,
    between: impl FnOnce(&mut State),
) -> [RunState; 2] {
    let call = Call::new();
    let mut tx = draft(fixture, request, Some("step")).unwrap();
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
    let path = std::env::temp_dir().join(format!("bigip-ha-{}-{name}", std::process::id()));
    let run = {
        let store = FileStore::open(&path).unwrap();
        let run = Executor::new(&store, &appliance)
            .admit("step", &preview, &edits)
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
        run
    };
    fixture.edit(between);
    let states = [(); 2].map(|()| {
        let store = FileStore::open(&path).unwrap();
        Executor::new(&store, &appliance)
            .drive(&call, &run)
            .unwrap()
            .state
    });
    std::fs::remove_dir_all(path).unwrap();
    states
}

#[test]
fn a_reopened_journal_settles_each_step_and_never_sends_again() {
    for (index, (reply, member, expected)) in [
        (Reply::Acknowledge, LOCAL, RunState::Committed),
        (Reply::AcknowledgeEarly, LOCAL, RunState::Committed),
        (Reply::LoseAfterEffect, LOCAL, RunState::Satisfied),
        (Reply::LoseBeforeEffect, LOCAL, RunState::InDoubt),
        (
            Reply::LoseAfterEffect,
            "02:00:00:00:00:02",
            RunState::InDoubt,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        for (case, (request, prepare, command, _)) in cases().into_iter().enumerate() {
            let fixture = fixture(reply);
            fixture.edit(prepare);
            let states = recover(&format!("{index}-{case}"), &fixture, &request, |state| {
                state.member = member;
                if let Some(command) = state.late.take() {
                    state.apply(&command);
                }
            });
            assert_eq!(states, [expected, expected], "{reply:?} {request:?}");
            assert_eq!(fixture.sent(), [command]);
        }
    }
}

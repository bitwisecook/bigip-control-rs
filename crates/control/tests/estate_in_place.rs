// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A stage whose devices change an access profile in place, before the switch,
//! and where the second of three devices refuses its switch. With the policy
//! `revert`, each device gets its earlier access policy again, also a device
//! that never switched.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use bigip_control::blocking::{Adaptor, Estate, EstateState, Phase, Providers, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::{Connection, HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Error, ObjectRef, Problem};
use bigip_object::Value;
use bigip_transport_fixture::{Device, Point};
use serde_json::json;

const WAF: &str = "/P/waf1";
const PROFILE: &str = "/P/portal";
const ENTRY: &str = "/P/portal_ent";
const ITEM: &str = "/mgmt/tm/apm/policy/policy-item/";
const DRAFT: &str = "/mgmt/tm/ltm/policy";
const COMMIT: &str = "/mgmt/tm/transaction/";
const NAMES: [&str; 3] = ["a", "b", "c"];

/// What happens after `b` refused its switch.
#[derive(Clone, Copy, PartialEq)]
enum Event {
    Nothing,
    /// Another writer changes the access policy of `b`.
    Outside,
    /// The first commit of the undo on `b` fails at this point.
    Commit(Point),
}

struct Lab {
    devices: [Device; 3],
    /// The device of each write of the access policy after the prepare.
    writes: Mutex<Vec<&'static str>>,
    prepared: AtomicBool,
    event: Mutex<Event>,
}

impl Lab {
    fn captions(&self) -> [String; 3] {
        [0, 1, 2].map(|index| {
            let state = self.devices[index].state();
            state.access_objects.items[ENTRY].clone()
        })
    }

    /// Whether traffic of each device uses the first WAF policy.
    fn on_first_waf(&self) -> [bool; 3] {
        [0, 1, 2]
            .map(|index| self.devices[index].ltm_policy_waf("/P/lp", "r1", "0") == Some(WAF.into()))
    }
}

struct Line(Arc<Lab>, usize);

impl HttpExchange for Line {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let Self(lab, index) = self;
        let device = &lab.devices[*index];
        if !lab.prepared.load(SeqCst) {
            return device.exchange(call, request);
        }
        let is =
            |method: &str, path: &str| request.method == method && request.path.starts_with(path);
        if is("PATCH", ITEM) {
            lab.writes.lock().unwrap().push(NAMES[*index]);
        }
        if NAMES[*index] == "b" {
            let mut event = lab.event.lock().unwrap();
            if is("POST", DRAFT) {
                device.fault("POST", DRAFT, false);
                if *event == Event::Outside {
                    let mut state = device.state();
                    state
                        .access_objects
                        .items
                        .insert(ENTRY.into(), "Theirs".into());
                    state.generation += 1;
                }
            }
            if let Event::Commit(point) = *event
                && is("PATCH", COMMIT)
                && lab.writes.lock().unwrap().contains(&"b")
            {
                device.fault_at("PATCH", COMMIT, point);
                *event = Event::Nothing;
            }
        }
        device.exchange(call, request)
    }
}

fn device() -> Device {
    let device = Device::default();
    device.add_waf_policy_at(
        "wpid",
        WAF,
        &json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]}),
    );
    device.add_ltm_policy("/P/lp", &[("r1", "0", WAF)]);
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(PROFILE, "/P/portal_ap", &[(ENTRY, "Start")]);
    device.add_virtual("/P/vs", &["/Common/http", PROFILE]);
    device
}

fn run(event: Event) -> Result<(Arc<Lab>, Estate, String, Error), Error> {
    let lab = Arc::new(Lab {
        devices: NAMES.map(|_| device()),
        writes: Mutex::default(),
        prepared: AtomicBool::new(false),
        event: Mutex::new(event),
    });
    let drivers = [0, 1, 2].map(|index| {
        let line = Line(lab.clone(), index);
        (NAMES[index], RestDriver::new(Connection::exchange(line)))
    });
    let estate = Estate::new(Adaptor::open(drivers, Providers::in_memory())?, vec![]);
    let stage = Stage {
        name: "all".into(),
        devices: NAMES.map(String::from).into(),
    };
    let mut tx = estate.transaction("release", &stage);
    tx.edit_each(|_, tx| {
        tx.set(
            &ObjectRef::new("asm/policy", WAF),
            &["enforcement-mode"],
            Value::Text("transparent".into()),
        );
        tx.set(
            &ObjectRef::new("apm/policy/policy-item", ENTRY),
            &["caption"],
            Value::Text("Begin".into()),
        );
    })?;
    let call = Call::new();
    let prepared = tx.prepare(&call)?;
    assert_eq!(lab.captions(), ["Begin"; 3], "in place, before the switch");
    let id = prepared.id().to_owned();
    lab.prepared.store(true, SeqCst);
    let error = prepared.commit(&call).unwrap_err();
    Ok((lab, estate, id, error))
}

/// The part of the message after the policy.
fn left(error: &Error) -> String {
    let message = &error.problem().message;
    let (refusal, left) = message.split_once("; policy revert; ").unwrap();
    assert_eq!(refusal, "b refused after the decision");
    left.into()
}

fn phases(estate: &Estate, id: &str) -> Result<[Phase; 3], Error> {
    let status = estate.status(id)?;
    Ok([0, 1, 2].map(|index| status.participants[index].1))
}

#[test]
fn each_device_gets_its_access_policy_again_in_reverse_order() -> Result<(), Error> {
    let (lab, estate, id, error) = run(Event::Nothing)?;
    assert!(matches!(error, Error::Partial(_)), "{error:?}");
    assert_eq!(left(&error), "no device keeps the change");
    assert_eq!(lab.captions(), ["Start"; 3]);
    assert_eq!(lab.on_first_waf(), [true; 3]);
    assert_eq!(*lab.writes.lock().unwrap(), ["c", "b", "a"]);
    assert_eq!(estate.status(&id)?.state, EstateState::Partial);
    assert_eq!(phases(&estate, &id)?, [Phase::Reverted; 3]);
    Ok(())
}

#[test]
fn a_change_of_another_writer_stays_and_stops_the_devices_before_it() -> Result<(), Error> {
    let (lab, estate, id, error) = run(Event::Outside)?;
    let left = left(&error);
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    let kept = format!(
        "not switched back: a; b keeps the changes from before its switch: {item}; b did not go back: bigip.preview.changed: "
    );
    assert!(left.starts_with(&kept), "{left}");
    assert_eq!(lab.captions(), ["Begin", "Theirs", "Start"]);
    assert_eq!(lab.on_first_waf(), [false, true, true]);
    assert_eq!(*lab.writes.lock().unwrap(), ["c"]);
    assert_eq!(estate.status(&id)?.state, EstateState::Partial);
    let phases = phases(&estate, &id)?;
    assert_eq!(phases, [Phase::Switched, Phase::Refused, Phase::Reverted]);
    Ok(())
}

#[test]
fn recovery_goes_on_from_an_undo_in_doubt() -> Result<(), Error> {
    for (point, arrived) in [(Point::AfterApply, true), (Point::AfterSend, false)] {
        let (lab, estate, id, error) = run(Event::Commit(point))?;
        assert!(matches!(error, Error::InDoubt(_)), "{error:?}");
        assert_eq!(estate.status(&id)?.state, EstateState::Decided);
        assert_eq!(phases(&estate, &id)?[1], Phase::InDoubt);

        let settled = estate.recover(&Call::new())?;
        assert_eq!(settled[0].state, EstateState::Partial);
        // A commit that never arrived is not sent again, so `b` keeps the
        // change, and `a` its switch.
        let (captions, writes) = if arrived {
            (["Start"; 3], &["c", "b", "a"][..])
        } else {
            (["Begin", "Begin", "Start"], &["c", "b"][..])
        };
        assert_eq!(lab.captions(), captions, "{point:?}");
        assert_eq!(*lab.writes.lock().unwrap(), writes, "nothing goes twice");
    }
    Ok(())
}

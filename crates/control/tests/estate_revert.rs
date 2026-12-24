// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The revert of a stage of separate devices, without a `ConfigSync` group:
//! the last switch goes back first, and a device that does not go back stops
//! the devices before it.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use bigip_control::blocking::{Adaptor, Estate, EstateState, Phase, Providers, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::{Connection, HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Error, Problem, pool};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/checkout";
const WEB: &str = "/P/web1:8443";
const COMMIT: &str = "/mgmt/tm/transaction/";
const NAMES: [&str; 4] = ["a", "b", "c", "d"];

/// What happens at the switch back of one device.
#[derive(Clone, Copy)]
enum Event {
    Nothing,
    /// The commit request does not go out.
    NotSent(&'static str),
    /// The device commits, and its reply is lost.
    Lost(&'static str),
    /// Another writer changes the second device at the switch back of the first.
    Outside(&'static str, &'static str),
}

struct Lab {
    devices: [Device; 4],
    /// The commit requests after the prepare, without those of the last device.
    commits: Mutex<Vec<&'static str>>,
    prepared: AtomicBool,
    event: Event,
}

impl Lab {
    fn device(&self, name: &str) -> &Device {
        &self.devices[NAMES.iter().position(|one| *one == name).unwrap()]
    }

    fn ratios(&self) -> [i64; 4] {
        [0, 1, 2, 3].map(|index| self.devices[index].ratio(POOL, WEB).unwrap())
    }
}

struct Line(Arc<Lab>, &'static str);

impl HttpExchange for Line {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let Self(lab, name) = self;
        let device = lab.device(name);
        let is_commit = request.method == "PATCH" && request.path.starts_with(COMMIT);
        if is_commit && lab.prepared.load(SeqCst) {
            let mut commits = lab.commits.lock().unwrap();
            let is_back = commits.contains(name);
            if *name != "d" {
                commits.push(name);
            }
            match lab.event {
                _ if *name == "d" => device.fault("PATCH", COMMIT, false),
                Event::NotSent(at) if is_back && at == *name => {
                    device.fault("PATCH", COMMIT, false);
                }
                Event::Lost(at) if is_back && at == *name => device.fault("PATCH", COMMIT, true),
                Event::Outside(at, other) if is_back && at == *name => {
                    let mut state = lab.device(other).state();
                    let pool = state.pools.get_mut(POOL).unwrap();
                    pool.members.get_mut(WEB).unwrap().ratio = 9;
                    pool.generation += 1;
                }
                _ => {}
            }
        }
        device.exchange(call, request)
    }
}

/// Changes the ratio from 2 to 4 on each device. The last device refuses.
fn run(event: Event) -> Result<(Arc<Lab>, Estate, String, Error), Error> {
    let lab = Arc::new(Lab {
        devices: NAMES.map(|_| Device::with_pool(POOL, &[(WEB, 2)])),
        commits: Mutex::default(),
        prepared: AtomicBool::new(false),
        event,
    });
    let line = |name| RestDriver::new(Connection::exchange(Line(lab.clone(), name)));
    let adaptor = Adaptor::open(NAMES.map(|name| (name, line(name))), Providers::in_memory())?;
    let estate = Estate::new(adaptor, vec![]);
    let stage = Stage {
        name: "all".into(),
        devices: NAMES.map(String::from).into(),
    };
    let mut tx = estate.transaction("release", &stage);
    tx.edit_each(|_, tx| {
        tx.edit(&pool(POOL), |pool| {
            pool.member(WEB).set_ratio(4);
        });
    })?;
    let call = Call::new();
    let prepared = tx.prepare(&call)?;
    let id = prepared.id().to_owned();
    lab.prepared.store(true, SeqCst);
    let error = prepared.commit(&call).unwrap_err();
    Ok((lab, estate, id, error))
}

/// The code of the outcome of each device.
fn codes(error: &Error) -> Vec<Option<&str>> {
    let Error::Partial(partial) = error else {
        panic!("expected a partial outcome: {error:?}");
    };
    let outcomes = partial.outcomes.iter();
    outcomes
        .map(|(_, error)| error.as_ref().map(|error| &*error.problem().code))
        .collect()
}

/// The part of the message after the policy.
fn left(error: &Error) -> String {
    let message = &error.problem().message;
    let (refusal, left) = message.split_once("; policy revert; ").unwrap();
    assert_eq!(refusal, "d refused after the decision");
    left.into()
}

fn phases(estate: &Estate, id: &str) -> Result<[Phase; 4], Error> {
    let status = estate.status(id)?;
    Ok([0, 1, 2, 3].map(|index| status.participants[index].1))
}

#[test]
fn separate_devices_go_back_in_reverse_switch_order() -> Result<(), Error> {
    let (lab, estate, id, error) = run(Event::Nothing)?;
    assert_eq!(codes(&error)[..3], [None; 3]);
    assert_eq!(left(&error), "no device keeps the change");
    assert_eq!(*lab.commits.lock().unwrap(), ["a", "b", "c", "c", "b", "a"]);
    assert_eq!(lab.ratios(), [2; 4]);
    assert_eq!(estate.status(&id)?.state, EstateState::Partial);
    let back = Phase::Reverted;
    assert_eq!(phases(&estate, &id)?, [back, back, back, Phase::Refused]);
    Ok(())
}

#[test]
fn a_device_that_does_not_go_back_stops_the_devices_before_it() -> Result<(), Error> {
    let (lab, estate, id, error) = run(Event::NotSent("b"))?;
    let left = left(&error);
    let codes = codes(&error);
    let reason = format!(
        "not switched back: a, b; b did not go back: {}: ",
        codes[1].unwrap()
    );
    assert!(left.starts_with(&reason), "{left}");
    assert_eq!(codes[0], Some("bigip.estate.partial"));
    assert!(codes[1].is_some() && codes[1] != codes[0], "{codes:?}");
    assert_eq!(codes[2], None);
    assert_eq!(lab.ratios(), [4, 4, 2, 2]);
    assert_eq!(*lab.commits.lock().unwrap(), ["a", "b", "c", "c", "b"]);
    assert_eq!(estate.status(&id)?.state, EstateState::Partial);
    assert_eq!(
        phases(&estate, &id)?,
        [
            Phase::Switched,
            Phase::Switched,
            Phase::Reverted,
            Phase::Refused
        ]
    );
    Ok(())
}

#[test]
fn a_change_after_a_switch_back_stops_the_devices_before_it() -> Result<(), Error> {
    let (lab, _, _, error) = run(Event::Outside("b", "c"))?;
    assert_eq!(
        codes(&error)[..3],
        [
            Some("bigip.estate.partial"),
            None,
            Some("bigip.preview.changed")
        ]
    );
    let left = left(&error);
    let reason = "not switched back: a; c changed after it went back: bigip.preview.changed: ";
    assert!(left.starts_with(reason), "{left}");
    assert_eq!(lab.ratios(), [4, 2, 9, 2]);
    Ok(())
}

#[test]
fn recovery_goes_on_from_a_switch_back_in_doubt() -> Result<(), Error> {
    let (lab, estate, id, error) = run(Event::Lost("c"))?;
    assert!(matches!(error, Error::InDoubt(_)), "{error:?}");
    assert_eq!(lab.ratios(), [4, 4, 2, 2]);
    assert_eq!(estate.status(&id)?.state, EstateState::Decided);
    assert_eq!(phases(&estate, &id)?[2], Phase::InDoubt);

    let settled = estate.recover(&Call::new())?;
    assert_eq!(settled[0].state, EstateState::Partial);
    assert_eq!(lab.ratios(), [2; 4]);
    assert_eq!(
        *lab.commits.lock().unwrap(),
        ["a", "b", "c", "c", "b", "a"],
        "nothing goes twice"
    );
    Ok(())
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A writer with no journal changes the pool after each request in turn. A
//! revert, a compensation, a retry and a resumed run must stop as stale. The
//! only change that a run can lose is one in the time of the commit request.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

use bigip_control::blocking::{self, Adaptor, Drivers, Estate, Providers, ReleasePolicy, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::{
    Connection, HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest,
};
use bigip_control::{Call, Error, Problem, pool};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const WEB2: &str = "/P/web2:8443";
const OUTSIDE: i64 = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Carrier {
    Rest,
    Tmsh,
}

const CARRIERS: [Carrier; 2] = [Carrier::Rest, Carrier::Tmsh];

/// Counts the requests after the first commit request.
#[derive(Default)]
struct Watch {
    armed: AtomicBool,
    seen: AtomicU32,
    /// The request after which the other writer changes the pool.
    change_after: AtomicU32,
    /// The request at which the process stops.
    stop_at: AtomicU32,
    changed: AtomicBool,
    asked: AtomicBool,
    /// The request after the change was a commit.
    lost_race: AtomicBool,
}

#[derive(Clone)]
struct Line {
    device: Device,
    member: &'static str,
    watch: Arc<Watch>,
}

impl Line {
    fn new(member: &'static str) -> Self {
        Self {
            device: Device::with_pool(POOL, &[(WEB1, 2), (WEB2, 1)]),
            member,
            watch: Arc::default(),
        }
    }

    fn change(&self) {
        let mut state = self.device.state();
        let pool = state.pools.get_mut(POOL).unwrap();
        pool.members.get_mut(self.member).unwrap().ratio = OUTSIDE;
        pool.generation += 1;
    }

    fn pass<T>(&self, commit: bool, send: impl FnOnce() -> T) -> T {
        let watch = &self.watch;
        if watch.changed.load(SeqCst) && !watch.asked.swap(true, SeqCst) {
            watch.lost_race.store(commit, SeqCst);
        }
        let number = watch.seen.load(SeqCst) + 1;
        if watch.armed.load(SeqCst) && watch.stop_at.load(SeqCst) == number {
            std::panic::resume_unwind(Box::new("the process stops"));
        }
        let reply = send();
        if watch.armed.load(SeqCst) {
            watch.seen.store(number, SeqCst);
            if watch.change_after.load(SeqCst) == number {
                self.change();
                watch.changed.store(true, SeqCst);
            }
        }
        if commit {
            watch.armed.store(true, SeqCst);
        }
        reply
    }

    fn drivers(&self, carrier: Carrier) -> Drivers {
        match carrier {
            Carrier::Rest => RestDriver::new(Connection::exchange(self.clone())).into(),
            Carrier::Tmsh => TmshDriver::new(Connection::tmsh(self.clone())).into(),
        }
    }

    fn check(&self, what: &str) {
        let ratio = self.device.ratio(POOL, self.member);
        assert!(
            ratio == Some(OUTSIDE) || self.watch.lost_race.load(SeqCst),
            "{what}: the change of the other writer is lost, the ratio is {ratio:?}"
        );
    }
}

impl HttpExchange for Line {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let commit = request.method == "PATCH" && request.path.starts_with("/mgmt/tm/transaction/");
        self.pass(commit, || self.device.exchange(call, request))
    }
}

impl TmshCarrier for Line {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let commit = request
            .input
            .as_ref()
            .is_some_and(|input| input.contains("submit cli transaction"));
        self.pass(commit, || self.device.run(call, request))
    }
}

fn set(tx: &mut blocking::Transaction) {
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(4);
    });
}

/// Runs `case` with the change after each request in turn, until a run ends
/// before the change. Gives how many changes were lost in a commit request.
fn each_request(case: impl Fn(u32) -> Result<Line, Error>) -> Result<u32, Error> {
    let mut lost = 0;
    for after in 1..200 {
        let line = case(after)?;
        if !line.watch.changed.load(SeqCst) {
            assert!(after > 5, "the case made too few requests");
            return Ok(lost);
        }
        line.check(&format!("change after request {after}"));
        lost += u32::from(line.device.ratio(POOL, line.member) != Some(OUTSIDE));
    }
    panic!("the case does not end");
}

#[test]
fn a_revert_stops_after_a_change_of_another_writer() -> Result<(), Error> {
    for carrier in CARRIERS {
        // The write of a member over REST carries each other member too.
        for member in [WEB1, WEB2] {
            let lost = each_request(|after| {
                let line = Line::new(member);
                line.watch.change_after.store(after, SeqCst);
                let adaptor =
                    Adaptor::open([("a", line.drivers(carrier))], Providers::in_memory())?;
                let mut tx = adaptor.device("a")?.transaction(Some("change"));
                set(&mut tx);
                let call = Call::new();
                let result = tx.commit(&call)?.revert(&call);
                let ratio = line.device.ratio(POOL, WEB1);
                match result {
                    // A change after the commit is a later change.
                    Ok(done) => assert!(done.is_committed() && ratio != Some(4)),
                    Err(error) => {
                        assert_eq!(error.problem().code, "bigip.preview.changed", "{error:?}");
                        assert!(matches!(error, Error::Stale(_)), "{error:?}");
                        assert_ne!(ratio, Some(2));
                    }
                }
                Ok(line)
            })?;
            println!("{carrier:?} {member}: lost {lost}");
            assert!(lost <= 1, "{carrier:?} {member}: {lost}");
        }
    }
    Ok(())
}

fn stage(policy: ReleasePolicy, carrier: Carrier, lines: [&Line; 2]) -> Result<bool, Error> {
    let [a, b] = lines;
    let adaptor = Adaptor::open(
        [("a", a.drivers(carrier)), ("b", b.drivers(carrier))],
        Providers::in_memory(),
    )?;
    let estate = Estate::new(adaptor, vec![]);
    let devices = Stage {
        name: "both".into(),
        devices: vec!["a".into(), "b".into()],
    };
    let mut tx = estate.transaction("release", &devices);
    tx.policy(policy);
    tx.edit_each(|_, t| set(t))?;
    let call = Call::new();
    let prepared = match tx.prepare(&call) {
        Ok(prepared) => prepared,
        Err(Error::Stale(_)) => return Ok(false),
        Err(error) => return Err(error),
    };
    match carrier {
        Carrier::Rest => b.device.fault("PATCH", "/mgmt/tm/transaction/", false),
        Carrier::Tmsh => b.device.fault("TMSH", "submit", false),
    }
    Ok(prepared.commit(&call).is_ok())
}

#[test]
fn a_compensation_stops_after_a_change_of_another_writer() -> Result<(), Error> {
    for carrier in CARRIERS {
        each_request(|after| {
            let (a, b) = (Line::new(WEB1), Line::new(WEB1));
            a.watch.change_after.store(after, SeqCst);
            assert!(!stage(ReleasePolicy::Revert, carrier, [&a, &b])?);
            assert_eq!(b.device.ratio(POOL, WEB1), Some(2));
            if !a.watch.changed.load(SeqCst) {
                assert_eq!(a.device.ratio(POOL, WEB1), Some(2));
            }
            Ok(a)
        })?;
    }
    Ok(())
}

#[test]
fn a_retry_stops_after_a_change_of_another_writer() -> Result<(), Error> {
    for carrier in CARRIERS {
        each_request(|after| {
            let (a, b) = (Line::new(WEB1), Line::new(WEB1));
            b.watch.change_after.store(after, SeqCst);
            let done = stage(ReleasePolicy::Retry, carrier, [&a, &b])?;
            if !b.watch.changed.load(SeqCst) {
                assert!(done && b.device.ratio(POOL, WEB1) == Some(4));
            }
            Ok(b)
        })?;
    }
    Ok(())
}

#[test]
fn a_resumed_revert_stops_after_a_change_of_another_writer() -> Result<(), Error> {
    for carrier in CARRIERS {
        let journal = std::env::temp_dir().join(format!(
            "bigip-outside-writer-{carrier:?}-{}",
            std::process::id()
        ));
        for stop in 1..200 {
            let _ = std::fs::remove_dir_all(&journal);
            let line = Line::new(WEB1);
            let open = || {
                Adaptor::open(
                    [("a", line.drivers(carrier))],
                    Providers::journal(&journal)?,
                )
            };
            let call = Call::new();
            let adaptor = open()?;
            let mut tx = adaptor.device("a")?.transaction(Some("change"));
            set(&mut tx);
            let outcome = tx.commit(&call)?;
            line.watch.seen.store(0, SeqCst);
            line.watch.stop_at.store(stop, SeqCst);
            let stopped =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| outcome.revert(&call)));
            line.watch.stop_at.store(0, SeqCst);
            drop((outcome, tx, adaptor));
            if stopped.is_ok() {
                assert!(stop > 5, "the revert made too few requests");
                assert_eq!(line.device.ratio(POOL, WEB1), Some(2));
                break;
            }
            line.change();
            open()?.recover(&call)?;
            assert_eq!(
                line.device.ratio(POOL, WEB1),
                Some(OUTSIDE),
                "{carrier:?}: stop at request {stop}"
            );
        }
        let _ = std::fs::remove_dir_all(&journal);
    }
    Ok(())
}

#[test]
fn a_cleared_field_goes_back_unless_another_writer_changed_it() -> Result<(), Error> {
    for carrier in CARRIERS {
        for outside in [false, true] {
            let line = Line::new(WEB1);
            let adaptor = Adaptor::open([("a", line.drivers(carrier))], Providers::in_memory())?;
            let mut tx = adaptor.device("a")?.transaction(None);
            tx.clear(&pool(POOL), &["members", WEB1, "ratio"]);
            let call = Call::new();
            let outcome = tx.commit(&call)?;
            assert_eq!(line.device.ratio(POOL, WEB1), Some(1), "{carrier:?}");
            if outside {
                line.change();
                let stale = outcome.revert(&call).unwrap_err();
                assert_eq!(stale.problem().code, "bigip.preview.changed");
                assert_eq!(line.device.ratio(POOL, WEB1), Some(OUTSIDE));
            } else {
                assert!(outcome.revert(&call)?.is_committed(), "{carrier:?}");
                assert_eq!(line.device.ratio(POOL, WEB1), Some(2), "{carrier:?}");
            }
        }
    }
    Ok(())
}

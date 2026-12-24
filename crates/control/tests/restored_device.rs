// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A restore of the device is a boundary for old baselines. The configuration,
//! the generations and the fences go back, while a program still has a loaded
//! transaction, a stored preview, the outcome of a run or its request ID. None
//! of them can write over what the restore gave.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use bigip_control::blocking::{Adaptor, Drivers, Providers, Transaction};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::{
    Connection, HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest,
};
use bigip_control::{Call, Class, Error, ObjectRef, Problem, Value, pool};
use bigip_transport_fixture::{Device, Generations, State};

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const WEB2: &str = "/P/web2:8443";
const REQUEST: &str = "change-1";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Carrier {
    Rest,
    Tmsh,
}

/// A connection to the device that is lost with the reply of a commit.
#[derive(Clone)]
struct Line {
    device: Device,
    is_cut_at_commit: Arc<AtomicBool>,
    is_down: Arc<AtomicBool>,
}

impl Line {
    fn pass<T>(
        &self,
        is_commit: bool,
        send: impl FnOnce() -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let lost = |delivery| {
            Problem::new(Class::Unavailable, "bigip.transport.lost-reply", "cut")
                .delivered(delivery)
        };
        if self.is_down.load(SeqCst) {
            return Err(lost(bigip_control::Delivery::NotSent));
        }
        let reply = send();
        if is_commit && self.is_cut_at_commit.load(SeqCst) {
            self.is_down.store(true, SeqCst);
            return Err(lost(bigip_control::Delivery::MaybeDelivered));
        }
        reply
    }
}

impl HttpExchange for Line {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let is_commit =
            request.method == "PATCH" && request.path.starts_with("/mgmt/tm/transaction/");
        self.pass(is_commit, || self.device.exchange(call, request))
    }
}

impl TmshCarrier for Line {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let input = request.input.as_deref().unwrap_or_default();
        self.pass(input.contains("submit cli transaction"), || {
            self.device.run(call, request)
        })
    }
}

struct Bench {
    line: Line,
    adaptor: Adaptor,
    generations: Generations,
    name: String,
}

impl Bench {
    fn new(carrier: Carrier, generations: Generations) -> Result<Self, Error> {
        let line = Line {
            device: Device::with_pool(POOL, &[(WEB1, 2), (WEB2, 1)]),
            is_cut_at_commit: Arc::default(),
            is_down: Arc::default(),
        };
        let drivers: Drivers = match carrier {
            Carrier::Rest => RestDriver::new(Connection::exchange(line.clone())).into(),
            Carrier::Tmsh => TmshDriver::new(Connection::tmsh(line.clone())).into(),
        };
        Ok(Self {
            line,
            adaptor: Adaptor::open([("east-a", drivers)], Providers::in_memory())?,
            generations,
            name: format!("{carrier:?}, {generations:?}"),
        })
    }

    /// An archive of the device at its generation now, with this ratio.
    fn archive_with(&self, member: &str, ratio: i64) -> State {
        let mut archive = self.line.device.archive();
        let pool = archive.pools.get_mut(POOL).unwrap();
        pool.members.get_mut(member).unwrap().ratio = ratio;
        archive
    }

    fn restore(&self, archive: &State) {
        self.line.device.restore(archive, self.generations);
    }

    /// A transaction that sets the ratio of the first member.
    fn draft(&self, request: Option<&str>, ratio: i64) -> Result<Transaction, Error> {
        let mut tx = self.adaptor.device("east-a")?.transaction(request);
        tx.edit(&pool(POOL), |p| {
            p.member(WEB1).set_ratio(ratio);
        });
        Ok(tx)
    }

    fn ratios(&self) -> [Option<i64>; 2] {
        [WEB1, WEB2].map(|member| self.line.device.ratio(POOL, member))
    }

    /// Checks that the change is refused with this code, and that nothing is sent.
    fn check_refused(&self, what: &str, code: &str, change: impl FnOnce() -> Result<(), Error>) {
        let before = (self.ratios(), self.line.device.state().commits);
        let refused = change().expect_err(what);
        assert_eq!(refused.problem().code, code, "{}: {what}", self.name);
        let after = (self.ratios(), self.line.device.state().commits);
        assert_eq!(after, before, "{}: {what}", self.name);
    }
}

fn each(test: impl Fn(&Bench) -> Result<(), Error>) -> Result<(), Error> {
    for carrier in [Carrier::Rest, Carrier::Tmsh] {
        for generations in [Generations::Archived, Generations::New] {
            // Each case starts with its own device and journal.
            test(&Bench::new(carrier, generations)?)?;
        }
    }
    Ok(())
}

#[test]
fn a_loaded_transaction_and_a_stored_preview_are_stale() -> Result<(), Error> {
    // The archive differs in the member of the change, then in the other one.
    for member in [WEB1, WEB2] {
        each(|bench| {
            let call = Call::new();
            let archive = bench.archive_with(member, 8);
            let mut loaded = bench.draft(None, 7)?;
            loaded.load(&call)?;
            let stored = loaded.stored();
            // The restore takes this later change back too.
            let mut later = bench.adaptor.device("east-a")?.transaction(None);
            later.edit(&pool(POOL), |p| {
                p.member(WEB2).set_ratio(3);
            });
            assert!(later.commit(&call)?.is_committed());
            bench.restore(&archive);

            bench.check_refused("a loaded transaction", "bigip.preview.changed", || {
                loaded.commit(&call).map(drop)
            });
            let mut again = bench.adaptor.device("east-a")?.restore(&stored)?;
            bench.check_refused("a stored preview", "bigip.preview.changed", || {
                again.commit(&call).map(drop)
            });

            // The program approves the preview of the new read.
            assert!(again.commit(&call)?.is_committed(), "{}", bench.name);
            let other = if member == WEB2 { 8 } else { 1 };
            assert_eq!(bench.ratios(), [Some(7), Some(other)], "{}", bench.name);
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn a_restore_that_gives_the_baseline_again_leaves_it_true() -> Result<(), Error> {
    each(|bench| {
        let call = Call::new();
        let archive = bench.line.device.archive();
        let mut loaded = bench.draft(None, 7)?;
        loaded.load(&call)?;
        bench.restore(&archive);
        // REST shows a new generation. tmsh has none, so it sees no change.
        if bench.name == "Rest, New" {
            bench.check_refused("a loaded transaction", "bigip.preview.changed", || {
                loaded.commit(&call).map(drop)
            });
        } else {
            assert!(loaded.commit(&call)?.is_committed(), "{}", bench.name);
            assert_eq!(bench.ratios(), [Some(7), Some(1)], "{}", bench.name);
        }
        Ok(())
    })
}

/// The archive has an object with the name of one that the run made.
#[test]
fn a_revert_of_a_create_does_not_delete_the_object_of_the_archive() -> Result<(), Error> {
    const MADE: &str = "/P/made";
    each(|bench| {
        let call = Call::new();
        let mut archive = bench.line.device.archive();
        let mut other = archive.pools[POOL].clone();
        other.members.retain(|name, _| name == WEB2);
        archive.pools.insert(MADE.into(), other);
        let mut tx = bench.adaptor.device("east-a")?.transaction(None);
        tx.add(&pool(MADE), []);
        let done = tx.commit(&call)?;
        assert!(done.is_committed());
        bench.restore(&archive);
        bench.check_refused("the revert of a create", "bigip.preview.changed", || {
            done.revert(&call).map(drop)
        });
        let state = bench.line.device.state();
        assert!(
            state.pools[MADE].members.contains_key(WEB2),
            "{}",
            bench.name
        );
        Ok(())
    })
}

#[test]
fn a_revert_does_not_write_over_the_restored_value() -> Result<(), Error> {
    each(|bench| {
        let call = Call::new();
        let archive = bench.archive_with(WEB1, 4);
        let before = bench.line.device.archive();
        let done = bench.draft(None, 5)?.commit(&call)?;
        bench.restore(&archive);
        bench.check_refused("a revert", "bigip.preview.changed", || {
            done.revert(&call).map(drop)
        });

        // The restore already took the change back, so nothing is left to do.
        bench.restore(&before);
        let commits = bench.line.device.state().commits;
        assert!(!done.revert(&call)?.is_committed(), "{}", bench.name);
        assert_eq!(bench.ratios(), [Some(2), Some(1)], "{}", bench.name);
        assert_eq!(bench.line.device.state().commits, commits);
        Ok(())
    })
}

#[test]
fn a_revert_of_a_run_that_the_archive_has_goes_on() -> Result<(), Error> {
    each(|bench| {
        let call = Call::new();
        let done = bench.draft(None, 5)?.commit(&call)?;
        let archive = bench.line.device.archive();
        assert!(bench.draft(None, 6)?.commit(&call)?.is_committed());
        bench.restore(&archive);
        assert!(done.revert(&call)?.is_committed(), "{}", bench.name);
        assert_eq!(bench.ratios(), [Some(2), Some(1)], "{}", bench.name);

        // The restore gives the change back after the revert.
        bench.restore(&archive);
        bench.check_refused("a second revert", "bigip.request.reused", || {
            done.revert(&call).map(drop)
        });
        Ok(())
    })
}

#[test]
fn a_request_id_does_not_report_a_change_that_the_restore_took_back() -> Result<(), Error> {
    each(|bench| {
        let call = Call::new();
        let archive = bench.line.device.archive();
        let done = bench.draft(Some(REQUEST), 5)?.commit(&call)?;
        assert!(done.is_committed());
        bench.restore(&archive);
        bench.check_refused("the same request", "bigip.request.reused", || {
            bench.draft(Some(REQUEST), 5)?.commit(&call).map(drop)
        });
        bench.check_refused("the same prepare", "bigip.request.reused", || {
            bench.draft(Some(REQUEST), 5)?.prepare(&call).map(drop)
        });

        assert!(
            bench
                .draft(Some("change-2"), 5)?
                .commit(&call)?
                .is_committed()
        );
        assert_eq!(bench.ratios(), [Some(5), Some(1)], "{}", bench.name);
        Ok(())
    })
}

/// Over tmsh, a new iRule is a merge, which has no fence.
#[test]
fn a_request_id_does_not_report_a_rule_that_the_restore_removed() -> Result<(), Error> {
    const CODE: &str = "when CLIENT_ACCEPTED {\n    log local0. new\n}";
    each(|bench| {
        let call = Call::new();
        let rule = ObjectRef::new("ltm/rule", "/P/web");
        let is_there = || {
            let state = bench.line.device.state();
            state
                .gtm
                .get("ltm/rule")
                .is_some_and(|rules| rules.contains_key("/P/web"))
        };
        let archive = bench.line.device.archive();
        let draft = || -> Result<Transaction, Error> {
            let mut tx = bench.adaptor.device("east-a")?.transaction(Some(REQUEST));
            tx.add(&rule, [("code".into(), Value::Text(CODE.into()))]);
            Ok(tx)
        };
        assert!(draft()?.commit(&call)?.is_committed(), "{}", bench.name);
        assert!(is_there(), "{}", bench.name);
        bench.restore(&archive);
        bench.check_refused("the same request", "bigip.request.reused", || {
            draft()?.commit(&call).map(drop)
        });
        assert!(!is_there(), "{}", bench.name);
        Ok(())
    })
}

#[test]
fn a_run_in_doubt_does_not_write_over_the_restored_value() -> Result<(), Error> {
    each(|bench| {
        let call = Call::new();
        let archive = bench.archive_with(WEB1, 4);
        bench.line.is_cut_at_commit.store(true, SeqCst);
        let lost = bench.draft(Some(REQUEST), 5)?.commit(&call).unwrap_err();
        assert!(
            matches!(lost, Error::InDoubt { .. }),
            "{}: {lost:?}",
            bench.name
        );
        assert_eq!(bench.ratios()[0], Some(5), "the device has the change");
        bench.line.is_cut_at_commit.store(false, SeqCst);
        bench.line.is_down.store(false, SeqCst);
        bench.restore(&archive);

        let commits = bench.line.device.state().commits;
        let runs = bench.adaptor.recover(&call)?;
        let states: Vec<&str> = runs.iter().map(|run| &*run.state).collect();
        assert_eq!(states, ["in-doubt"], "{}: {runs:?}", bench.name);
        assert_eq!(bench.ratios(), [Some(4), Some(1)], "{}", bench.name);
        assert_eq!(bench.line.device.state().commits, commits);
        Ok(())
    })
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A fenced tmsh change whose exchange ends with no sign of a failure: the
//! fence tells whether it committed, and nothing goes twice.

#![expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]

#[path = "support/ssh.rs"]
mod ssh;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::{Call, Problem};
use bigip_execution::{Executor, FileStore, MemoryStore, RunState};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};
use bigip_transport_fixture::Device;
use ssh::{Close, Control, Login, Point, Server};

const PROBE: &str = "/P/probe";

/// A device whose answer to a transaction is empty, with this exit status.
struct Silent {
    device: Device,
    applies: bool,
    exit: Option<i32>,
}

impl TmshCarrier for Silent {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let submits = |input: &String| input.contains("submit cli transaction");
        if !request.input.as_ref().is_some_and(submits) {
            return self.device.run(call, request);
        }
        if self.applies {
            self.device.run(call, request)?;
        }
        Ok(TmshReply {
            exit: self.exit,
            ..TmshReply::default()
        })
    }
}

/// The state after the commit and after a recovery, and the interval on the
/// device.
fn drive(applies: bool, exit: Option<i32>) -> (RunState, RunState, i64) {
    let device = Device::with_pool("/P/checkout", &[]);
    device.add_monitor(PROBE, 5);
    let codec = Arc::new(TmshCodec::new(Silent {
        device: device.clone(),
        applies,
        exit,
    }));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
    let monitor = ObjectRef::new("ltm/monitor/http", PROBE);
    let edits = [Edit::Set {
        key: monitor.clone(),
        path: FieldPath::new(["interval"]),
        value: Value::Integer(9),
    }];
    let call = Call::new();
    let view = appliance.load(&call, &[monitor]).unwrap();
    let preview = appliance.preview(&view, &edits);
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-1", &preview, &edits).unwrap();
    let first = executor.drive(&call, &run).unwrap();
    executor.recover(&call, Duration::from_secs(3600)).unwrap();
    let after = executor.status(&run).unwrap();
    assert_eq!(after.attempts.len(), 1);
    let interval = device.state().monitors[PROBE].interval;
    (first.state, after.state, interval)
}

#[test]
fn a_cut_connection_is_committed_only_when_the_fence_shows_it() {
    let committed = (RunState::Committed, RunState::Committed, 9);
    let doubt = (RunState::InDoubt, RunState::InDoubt, 5);
    assert_eq!(drive(true, None), committed);
    assert_eq!(drive(false, None), doubt);
}

#[test]
fn an_exit_status_of_zero_is_no_proof_without_the_change_or_its_fence() {
    let committed = (RunState::Committed, RunState::Committed, 9);
    let doubt = (RunState::InDoubt, RunState::InDoubt, 5);
    assert_eq!(drive(true, Some(0)), committed);
    assert_eq!(drive(false, Some(0)), doubt);
}

/// A change of the monitor, and the interval before and after it. `None` is
/// no monitor.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Create,
    Change,
    Delete,
}

impl Kind {
    fn edit(self, key: ObjectRef) -> Edit {
        let interval = Value::Integer(9);
        match self {
            Self::Create => Edit::Add {
                key,
                fields: BTreeMap::from([("interval".into(), interval)]),
            },
            Self::Change => Edit::Set {
                key,
                path: FieldPath::new(["interval"]),
                value: interval,
            },
            Self::Delete => Edit::Delete { key },
        }
    }

    fn images(self) -> (Option<i64>, Option<i64>) {
        match self {
            Self::Create => (None, Some(9)),
            Self::Change => (Some(5), Some(9)),
            Self::Delete => (Some(5), None),
        }
    }
}

/// Cuts one change. After a closed channel, the reads end without an exit
/// status too, so only the recovery from the journal can settle the run.
/// Gives the number of logins of the first commit.
fn cut(login: Login, point: Point, close: Close, kind: Kind) -> usize {
    let case = format!("{login:?} {point:?} {close:?} {kind:?}");
    let cut_reads = close == Close::Channel;
    let device = Device::with_pool("/P/checkout", &[]);
    let (before, after) = kind.images();
    if let Some(interval) = before {
        device.add_monitor(PROBE, interval);
    }
    let control = Arc::new(Control::default());
    let server = Server {
        device: device.clone(),
        login,
        point,
        close,
        then_cut_reads: cut_reads,
        control: control.clone(),
    };
    let (ssh, _hosts) = server.start();
    let codec = Arc::new(TmshCodec::new(ssh.clone()));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
    let monitor = ObjectRef::new("ltm/monitor/http", PROBE);
    let edits = [kind.edit(monitor.clone())];
    let call = Call::new();
    let view = appliance.load(&call, &[monitor]).unwrap();
    let preview = appliance.preview(&view, &edits);

    let journal = std::env::temp_dir().join(format!(
        "bigip-execution-cut-{}-{}",
        std::process::id(),
        ssh.authority().replace(':', "-")
    ));
    let settled = if point.applies() {
        RunState::Committed
    } else {
        RunState::InDoubt
    };
    let logins = || control.logins.load(Ordering::SeqCst);
    let (run, used) = {
        let store = FileStore::open(&journal).unwrap();
        let executor = Executor::new(&store, &appliance);
        let run = executor.admit("req-1", &preview, &edits).unwrap();
        let before = logins();
        let first = executor.drive(&call, &run).unwrap();
        let used = logins() - before;
        let expected = if cut_reads {
            RunState::InDoubt
        } else {
            settled
        };
        assert_eq!(first.state, expected, "{case}: {first:#?}");
        (run, used)
    };
    control.cut_reads.store(false, Ordering::SeqCst);
    let store = FileStore::open(&journal).unwrap();
    let executor = Executor::new(&store, &appliance);
    executor.recover(&call, Duration::from_secs(3600)).unwrap();
    let record = executor.status(&run).unwrap();
    assert_eq!(record.state, settled, "{case}: {record:#?}");
    assert_eq!(record.attempts.len(), 1, "{case}");
    assert_eq!(control.changes.load(Ordering::SeqCst), 1, "{case}");
    let shown = device.state().monitors.get(PROBE).map(|m| m.interval);
    let expected = if point.applies() { after } else { before };
    assert_eq!(shown, expected, "{case}");
    std::fs::remove_dir_all(journal).unwrap();
    used
}

fn cut_each(login: Login, close: Close) {
    for point in [
        Point::BeforeRequest,
        Point::AfterRequest,
        Point::AfterEffect,
        Point::PartOfOutput,
        Point::BeforeStatus,
    ] {
        for kind in [Kind::Create, Kind::Change, Kind::Delete] {
            cut(login, point, close, kind);
        }
    }
}

#[test]
fn a_dropped_connection_with_a_bash_login_settles_by_the_fence() {
    cut_each(Login::Bash, Close::Connection);
}

#[test]
fn a_dropped_connection_with_a_tmsh_login_settles_by_the_fence() {
    cut_each(Login::Tmsh, Close::Connection);
}

#[test]
fn a_closed_channel_with_a_bash_login_settles_by_the_fence() {
    cut_each(Login::Bash, Close::Channel);
}

#[test]
fn a_closed_channel_with_a_tmsh_login_settles_by_the_fence() {
    cut_each(Login::Tmsh, Close::Channel);
}

/// Each tmsh command had a login of its own, and one commit had 24 (LAB-86).
#[test]
fn a_commit_logs_in_for_its_change_and_for_its_readback() {
    for login in [Login::Bash, Login::Tmsh] {
        for kind in [Kind::Create, Kind::Change, Kind::Delete] {
            let logins = cut(login, Point::Never, Close::Connection, kind);
            assert!(logins <= 2, "{login:?} {kind:?}: {logins}");
        }
    }
}

#[test]
fn a_silent_peer_ends_the_exchange_before_its_limit() {
    std::thread::scope(|scope| {
        for login in [Login::Bash, Login::Tmsh] {
            for point in [Point::AfterRequest, Point::AfterEffect] {
                scope.spawn(move || {
                    let start = Instant::now();
                    cut(login, point, Close::Silence, Kind::Change);
                    let limit = bigip_transport_ssh::DEFAULT_TIMEOUT;
                    assert!(start.elapsed() < limit, "{login:?} {point:?}");
                });
            }
        }
    });
}

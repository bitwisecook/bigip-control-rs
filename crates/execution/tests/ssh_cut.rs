// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A fenced tmsh change whose exchange ends with no sign of a failure: the
//! fence tells whether it committed, and nothing goes twice.

use std::sync::Arc;
use std::time::Duration;

use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::{Call, Problem};
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};
use bigip_transport_fixture::Device;

const PROBE: &str = "/P/probe";

/// A device whose answer to a transaction is empty, with this exit status.
struct Silent {
    device: Device,
    applies: bool,
    exit: Option<i32>,
}

impl TmshCarrier for Silent {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        if request.input.is_none() {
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

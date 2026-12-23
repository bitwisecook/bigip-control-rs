// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! tmsh of 21.1.0.4 goes on after a line that it does not take, and `submit`
//! then commits the other lines with the fence. A run never sends the
//! `submit` after such a line, and it never says `refused` when the device
//! changed.

use std::sync::Arc;

use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::{Call, Class, Problem};
use bigip_execution::{Executor, MemoryStore, RunRecord, RunState, problem_of};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};
use bigip_transport_fixture::Device;

const ONE: &str = "/P/one";
const TWO: &str = "/P/two";

/// Which inputs have a line that tmsh does not take.
#[derive(Clone, Copy)]
enum Bad {
    Each,
    WithSubmit,
}

/// A device that does not take the lines that have this text.
struct Broken {
    device: Device,
    text: &'static str,
    bad: Bad,
}

impl TmshCarrier for Broken {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let mut request = request.clone();
        if let Some(input) = &mut request.input
            && (matches!(self.bad, Bad::Each) || input.contains("submit cli transaction"))
        {
            let lines = input.lines().map(|line| {
                if line.contains(self.text) {
                    "modify ltm no-such-kind x\n".to_owned()
                } else {
                    format!("{line}\n")
                }
            });
            *input = lines.collect();
        }
        self.device.run(call, &request)
    }
}

/// Changes the interval of both monitors in one transaction. Gives the run,
/// its state after a recovery, the intervals, and the number of submits.
fn drive(text: &'static str, bad: Bad) -> (RunRecord, RunState, [i64; 2], usize) {
    let device = Device::with_pool("/P/checkout", &[]);
    device.add_monitor(ONE, 5);
    device.add_monitor(TWO, 5);
    let codec = Arc::new(TmshCodec::new(Broken {
        device: device.clone(),
        text,
        bad,
    }));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
    let keys = [ONE, TWO].map(|name| ObjectRef::new("ltm/monitor/http", name));
    let edits = keys.clone().map(|key| Edit::Set {
        key,
        path: FieldPath::new(["interval"]),
        value: Value::Integer(9),
    });
    let call = Call::new();
    let view = appliance.load(&call, &keys).unwrap();
    let preview = appliance.preview(&view, &edits);
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-1", &preview, &edits).unwrap();
    let first = executor.drive(&call, &run).unwrap();
    executor
        .recover(&call, std::time::Duration::from_secs(3600))
        .unwrap();
    let after = executor.status(&run).unwrap();
    let state = device.state();
    let submits = state
        .log
        .iter()
        .filter(|(_, text)| text.contains("submit cli transaction"));
    let intervals = [ONE, TWO].map(|name| state.monitors[name].interval);
    (first, after.state, intervals, submits.count())
}

#[test]
fn a_line_that_tmsh_does_not_take_stops_the_run_before_the_submit() {
    for text in [ONE, TWO, "bigip_fence"] {
        let (run, after, intervals, submits) = drive(text, Bad::Each);
        assert_eq!((run.state, after), (RunState::Refused, RunState::Refused));
        assert_eq!((intervals, submits), ([5, 5], 0), "{text}");
        let problem = problem_of(&run).unwrap();
        assert!(problem.message.contains("Syntax Error"), "{problem}");
    }
}

#[test]
fn a_commit_in_part_is_not_a_refusal_and_names_what_is_missing() {
    for (text, missing, intervals) in [
        ("monitor http /P/one", ONE, [5, 9]),
        ("monitor http /P/two", TWO, [9, 5]),
    ] {
        let (run, after, shown, submits) = drive(text, Bad::WithSubmit);
        assert_eq!(
            (run.state, after),
            (RunState::Committed, RunState::Committed)
        );
        assert_eq!((shown, submits), (intervals, 1));
        let problem = problem_of(&run).unwrap();
        assert_eq!(problem.class, Class::Integrity);
        assert!(problem.message.contains(missing), "{problem}");
    }
}

#[test]
fn a_commit_without_its_fence_stays_in_doubt() {
    let (run, after, intervals, _) = drive("bigip_fence", Bad::WithSubmit);
    assert_eq!((run.state, after), (RunState::InDoubt, RunState::InDoubt));
    assert_eq!(intervals, [9, 9]);
}

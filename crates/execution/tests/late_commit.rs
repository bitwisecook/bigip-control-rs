// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A commit that the network holds back while another program changes the same
//! pool. Before the cleanup of the other run, its fence refuses the late
//! commit. After it, a REST transaction is past its time limit on the device.

use std::sync::Arc;
use std::time::Duration;

use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::{Appliance, Bound, Preview, Writes};
use bigip_call::Call;
use bigip_execution::{Executor, LATE_COMMIT, MemoryStore, RunState};
use bigip_object::Value;
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{HttpExchange, HttpRequest, TmshCarrier, TmshRequest};
use bigip_transport_fixture::{Device, Point};
use serde_json::Value as Json;

const POOL: &str = "/Payments/checkout";
const WEB1: &str = "/Payments/web1:8443";
const TRANSACTION: &str = "/mgmt/tm/transaction";

fn rest(device: &Device) -> Appliance {
    let codec = Arc::new(RestCodec::new(device.clone()));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    Appliance::new("east-a", Bound::Codec(codec), Some(writes))
}

fn tmsh(device: &Device) -> Appliance {
    let codec = Arc::new(TmshCodec::new(device.clone()));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    Appliance::new("east-a", Bound::Codec(codec), Some(writes))
}

fn ratio(value: i64) -> Edit {
    Edit::Set {
        key: pool(POOL),
        path: FieldPath::new(["members", WEB1, "ratio"]),
        value: Value::Integer(value),
    }
}

/// Two programs, each with its own journal, that read the same baseline. The
/// commit of the first is held back, and the second commits.
struct Race {
    device: Device,
    appliance: Appliance,
    first: MemoryStore,
    second: MemoryStore,
}

impl Race {
    fn new(appliance: fn(&Device) -> Appliance, method: &str, commit: &str) -> Self {
        let device = Device::with_pool(POOL, &[(WEB1, 2)]);
        let race = Self {
            appliance: appliance(&device),
            device,
            first: MemoryStore::default(),
            second: MemoryStore::default(),
        };
        let view = race.appliance.load(&Call::new(), &[pool(POOL)]).unwrap();
        let previews = [5, 7].map(|value| race.appliance.preview(&view, &[ratio(value)]));
        race.device.fault_at(method, commit, Point::AfterSend);
        let state = race.run(&race.first, "req-first", &previews[0], 5);
        assert_eq!(state, RunState::InDoubt);
        let state = race.run(&race.second, "req-second", &previews[1], 7);
        assert_eq!(state, RunState::Committed);
        race
    }

    fn run(&self, store: &MemoryStore, id: &str, preview: &Preview, value: i64) -> RunState {
        let executor = Executor::new(store, &self.appliance);
        let run = executor.admit(id, preview, &[ratio(value)]).unwrap();
        executor.drive(&Call::new(), &run).unwrap().state
    }

    fn recover(&self, store: &MemoryStore, late_commit: Duration) -> Option<RunState> {
        let executor = Executor::new(store, &self.appliance);
        let runs = executor.recover(&Call::new(), late_commit).unwrap();
        runs.first().map(|run| run.state)
    }

    /// The first request of the log with this method and this text.
    fn sent(&self, method: &str, text: &str) -> String {
        let state = self.device.state();
        let found = |(m, line): &&(String, String)| m == method && line.contains(text);
        state.log.iter().find(found).unwrap().1.clone()
    }

    fn late_patch(&self) -> u16 {
        let path = self.sent("PATCH", TRANSACTION);
        let request = HttpRequest::new("PATCH", path);
        self.device.exchange(&Call::new(), &request).unwrap().status
    }

    /// The device counts the removal of a fence as a commit.
    fn keeps_the_second_change(&self, commits: u32) {
        assert_eq!(self.device.ratio(POOL, WEB1), Some(7));
        assert_eq!(self.device.state().commits, commits);
    }
}

#[test]
fn a_rest_commit_that_arrives_before_the_cleanup_loses_the_race() {
    let race = Race::new(rest, "PATCH", TRANSACTION);
    assert_eq!(race.recover(&race.second, LATE_COMMIT), None);
    assert_eq!(race.device.state().data_groups.len(), 1);
    assert_eq!(race.late_patch(), 409);
    race.keeps_the_second_change(1);
    let state = race.recover(&race.first, LATE_COMMIT);
    assert_eq!(state, Some(RunState::LostRace));
}

#[test]
fn a_rest_commit_that_arrives_after_the_cleanup_finds_no_transaction() {
    let race = Race::new(rest, "PATCH", TRANSACTION);
    // The device removes an idle transaction before a cleanup is due.
    let begin = HttpRequest::new("POST", TRANSACTION);
    let reply = race.device.exchange(&Call::new(), &begin).unwrap();
    let reply: Json = serde_json::from_slice(&reply.body).unwrap();
    assert!(reply["timeoutSeconds"].as_u64().unwrap() < LATE_COMMIT.as_secs());
    let expired = HttpRequest::new("DELETE", race.sent("PATCH", TRANSACTION));
    race.device.exchange(&Call::new(), &expired).unwrap();

    let state = race.recover(&race.second, Duration::ZERO);
    assert_eq!(state, Some(RunState::Committed));
    assert!(race.device.state().data_groups.is_empty());
    assert_eq!(race.late_patch(), 404);
    race.keeps_the_second_change(2);
    // Nothing on the device names the winner now, and nothing goes again.
    let state = race.recover(&race.first, LATE_COMMIT);
    assert_eq!(state, Some(RunState::InDoubt));
    race.keeps_the_second_change(2);
}

#[test]
fn a_tmsh_commit_that_arrives_in_the_window_loses_the_race() {
    let race = Race::new(tmsh, "TMSH", "submit cli transaction");
    assert_eq!(race.recover(&race.second, LATE_COMMIT), None);
    let late = TmshRequest {
        command: None,
        input: Some(race.sent("TMSH", "submit cli transaction")),
        secret: false,
    };
    let reply = race.device.run(&Call::new(), &late).unwrap();
    assert!(reply.stdout.contains("already exists"), "{}", reply.stdout);
    race.keeps_the_second_change(1);
    let state = race.recover(&race.first, LATE_COMMIT);
    assert_eq!(state, Some(RunState::LostRace));
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Runs the native BIG-IP layers on recorded exchanges and saved captures. It
//! uses no network.

use std::{collections::BTreeMap, error::Error, path::Path};

use bigip_adaptor::{
    codec::{archive::ManagedArchive, rest::ManagedReads, tmsh::managed_read},
    projection::{MonitorPolicy, Projected},
};
use bigip_control::{
    Call, ObjectId, Problem,
    application::{GateDecision, Release, Rollout},
    driver::{
        archive::{self, Format, Open},
        rest::RestDriver,
    },
    estate::{
        Authority, Backend, BackendError, Journal, JournalStore, Manifest, Mode, Plan, PlanStep,
        lifecycle::{Change, CheckedChange, Observation, WriteResult},
    },
    profile::{RecordOrder, ReplayScope, disassemble, replay},
    stats::rest::{ConnectionQuery, RestSamples},
    transport::{HttpExchange, HttpReply, HttpRequest, TmshReadCarrier, TmshReply},
};
use serde::Deserialize;
use serde_json::{Value, json};

// These files take the place of devices.
const ESTATE: &str = include_str!("../../../fixtures/estate/checkout-estate.json");
const RELEASE: &str = include_str!("../../../fixtures/estate/checkout-two-site-release.json");
const TRACE: &str = include_str!("../../../fixtures/profiler/branch-trace.txt");
const BYTECODE: &str = include_str!("../../../fixtures/profiler/opcode-probe.jsonl");
const STATS_CAPTURE: &str = include_str!("../../../fixtures/rest-stats.jsonl");
const CONNECTION_STATS: &str = "/mgmt/tm/sys/connection";
const RULE_STATS: &str = "/mgmt/tm/ltm/rule/~Common~checkout_rule/stats";
const VIRTUAL: &str = "/Common/checkout";

// Gives the recorded reply for each path of iControl REST.
struct RecordedRest;

impl RecordedRest {
    fn body(path: &str, query: Option<&str>) -> Value {
        match path {
            "/mgmt/tm/ltm/virtual/~Common~checkout" => {
                json!({"kind": "tm:ltm:virtual:virtualstate", "fullPath": VIRTUAL,
                       "generation": 7, "rules": ["/Common/example"]})
            }
            "/mgmt/tm/sys/version" => json!({"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.1"}, "Build": {"description": "0.0.26"}
            }}}}}),
            "/mgmt/tm/cm/device" => json!({"items": [{"selfDevice": true, "machineId": "east-a"}]}),
            CONNECTION_STATS => {
                assert_eq!(query, Some("options=cs-server-port,19960,all-properties"));
                recorded_stats("tm:sys:connection:connectionstats")
            }
            RULE_STATS => recorded_stats("tm:ltm:rule:rulestats"),
            path => unreachable!("no recorded response for {path}"),
        }
    }
}

impl HttpExchange for RecordedRest {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        let (path, query) = request
            .path
            .split_once('?')
            .map_or((request.path.as_str(), None), |(path, query)| {
                (path, Some(query))
            });
        Ok(HttpReply {
            status: 200,
            headers: Vec::new(),
            body: Self::body(path, query).to_string().into_bytes(),
        })
    }
}

// Finds one recorded table of statistics.
fn recorded_stats(kind: &str) -> Value {
    STATS_CAPTURE
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|row| row["kind"] == kind)
        .unwrap_or_else(|| panic!("no captured {kind}"))
}

// Gives the recorded reply for one tmsh command.
struct RecordedTmsh;

impl TmshReadCarrier for RecordedTmsh {
    fn read_tmsh(&self, _: &Call, shell: &str, _: &str) -> Result<TmshReply, Problem> {
        assert_eq!(shell, "tmsh -q list ltm virtual /Common/checkout");
        Ok(TmshReply {
            stdout: "ltm virtual /Common/checkout {\n rules { /Common/example }\n}\n".into(),
            exit: Some(0),
            ..TmshReply::default()
        })
    }
}

// Reads the same virtual server in three ways, and compares the results.
fn read_appliance_layers() -> Result<(), Box<dyn Error>> {
    let call = Call::new();
    // The lowest layer gives the JSON of iControl REST.
    let response =
        RestDriver::new(RecordedRest).get(&call, "/mgmt/tm/ltm/virtual/~Common~checkout")?;
    assert_eq!(response["fullPath"], VIRTUAL);
    // Statistics have their own reader. It gives the connections, and the time that an iRule uses.
    let samples = RestSamples::connect(&call, RecordedRest)?;
    let connections = samples.connections(
        &call,
        ConnectionQuery {
            listener_port: 19960,
        },
    )?;
    for row in connections.table.connections {
        println!(
            "client {:?}, listener {:?}, origin {:?}",
            row.client, row.listener, row.origin
        );
    }
    let timing = samples.rule_timing(&call, &"/Common/checkout_rule".parse()?)?;
    for event in timing.timing.events {
        println!("{} timing executions: {:?}", event.event, event.executions);
    }

    // Ask for the iRules of the virtual server, and for nothing more.
    let object = ObjectId::new("east", "ltm/virtual", VIRTUAL);
    let projection = json!({"rule_paths": null});
    // First read them through iControl REST.
    let rest = ManagedReads::connect(&call, RecordedRest)?;
    let live = rest.observe(&call, Some("machineId:east-a"), &object, &projection)?;
    assert!(matches!(live, Projected::Present { ref revision, .. } if revision.ends_with(":7")));
    // Then read them through tmsh.
    let read = managed_read(&call, &RecordedTmsh, &object, &projection)?;
    // Then read them from a saved configuration.
    let source = bigip_control::transport::file::File::new(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/checkout.scf"),
    );
    let archive = archive::open(
        &call,
        &source,
        Open {
            format: Some(Format::Scf),
            passphrase: None,
        },
    )?;
    let archive = ManagedArchive::from_set(&call, archive.set)?;
    let historical = archive.observe(&object, &projection)?;
    // The three results are the same.
    for observation in [live, read, historical] {
        assert!(matches!(observation, Projected::Present { value, .. }
            if value["rule_paths"] == json!(["/Common/example"])));
    }

    // A checked change has the state that the program expects to find. Another state stops the
    // change.
    let desired = json!({"rule_paths": ["/Common/another"]});
    let baseline = Observation::Present {
        revision: "fixture-revision-7".into(),
        owner: Some("checkout".into()),
        value: json!({"rule_paths": ["/Common/example"]}),
        restorable: true,
    };
    let change = CheckedChange {
        object: &object,
        expected: &baseline,
        owner: "checkout",
        change: Change::Ensure(&desired),
    };
    assert!(change.operations().is_some());
    // Two programs that change the same object use the same fence, so only one of them can write.
    println!(
        "checked fence: {}",
        bigip_control::estate::CooperativeFence::for_change(change)?.name()
    );
    // The library also reads the monitor rule of a pool.
    let monitor = "min 1 of { /Common/tcp /Common/https }".parse::<MonitorPolicy>()?;
    assert_eq!(monitor.projection()["minimum"], 1);
    Ok(())
}

// The file has the estate that we want, and the objects that are there now.
#[derive(Deserialize)]
struct EstateRequest {
    manifest: Manifest,
    observed: Vec<Observed>,
}

#[derive(Deserialize)]
struct Observed {
    id: ObjectId,
    observation: Observation,
}

// Shows what a deployment of an estate would do to each object. It changes nothing.
fn preview_estate() -> Result<(), Box<dyn Error>> {
    let input: EstateRequest = serde_json::from_str(ESTATE)?;
    let observations = input
        .observed
        .into_iter()
        .map(|row| (row.id, row.observation))
        .collect();
    let plan = Plan::build(input.manifest)?;
    for step in plan.preview(&observations) {
        println!("{:?} {}", step.action, step.id.name());
    }
    Ok(())
}

// Takes the place of a worker that writes to a device. It refuses one object, to show the
// recovery.
struct FixtureWorker {
    objects: BTreeMap<ObjectId, Observation>,
    reject: ObjectId,
    revision: u64,
}

impl Backend for FixtureWorker {
    fn observe(&mut self, _: &Authority, id: &ObjectId) -> Result<Observation, BackendError> {
        self.objects
            .get(id)
            .cloned()
            .ok_or_else(|| format!("missing {}", id.name()).into())
    }

    // Before the first write, make sure that each change can be undone.
    fn qualify(&mut self, _: &Authority, change: CheckedChange<'_>) -> Result<(), BackendError> {
        change
            .operations()
            .ok_or_else(|| "inverse unavailable".into())
            .map(|_| ())
    }

    // Write only if the object is still as the plan expects.
    fn write(&mut self, _: &Authority, change: CheckedChange<'_>) -> WriteResult {
        if self.objects.get(change.object) != Some(change.expected) {
            return WriteResult::Refused("fixture baseline changed".into());
        }
        self.revision += 1;
        let next = match change.change {
            Change::Ensure(_) if change.object == &self.reject => {
                return WriteResult::Refused("fixture west refused promotion".into());
            }
            Change::Ensure(value) => Observation::Present {
                revision: self.revision.to_string(),
                owner: Some(change.owner.into()),
                value: value.clone(),
                restorable: true,
            },
            Change::Restore(previous) => previous.clone(),
            Change::Delete => Observation::Absent,
        };
        self.objects.insert(change.object.clone(), next);
        WriteResult::Applied
    }

    // After a write, read the object again and compare it with the plan.
    fn verify(&mut self, _: &Authority, step: &PlanStep) -> Result<(), BackendError> {
        match self.objects.get(&step.object.id) {
            Some(Observation::Present { value, .. }) if *value == step.object.desired => Ok(()),
            _ => Err("fixture verification failed".into()),
        }
    }

    fn verify_restored(
        &mut self,
        _: &Authority,
        step: &PlanStep,
        expected: &Observation,
    ) -> Result<(), BackendError> {
        if self.objects.get(&step.object.id) == Some(expected) {
            Ok(())
        } else {
            Err("fixture restore verification failed".into())
        }
    }

    fn drained(&mut self, _: &Authority, _: &PlanStep) -> Result<(), BackendError> {
        Ok(())
    }
}

// Keeps the journal in memory. A real program keeps it on a disk.
#[derive(Default)]
struct FixtureJournal(Option<Value>);

impl JournalStore for FixtureJournal {
    fn checkpoint(&mut self, journal: &Journal) -> Result<(), BackendError> {
        self.0 = Some(serde_json::to_value(journal).map_err(|error| error.to_string())?);
        Ok(())
    }
}

// Moves the traffic of two sites to a new version. The second site refuses, so the first one goes
// back.
fn rehearse_release() -> Result<(), Box<dyn Error>> {
    // Read the release, and make its stages.
    let release: Release = serde_json::from_str(RELEASE)?;
    let east = release.ingress["east"].listener.clone();
    let west = release.ingress["west"].listener.clone();
    let mut rollout = Rollout::new(release)?;
    // Start from the state before the release.
    let mut objects = BTreeMap::new();
    for stage in rollout.stages().iter().rev() {
        for step in stage.estate.steps() {
            let id = &step.object.id;
            objects.insert(
                id.clone(),
                Observation::Present {
                    revision: "fixture-baseline".into(),
                    owner: Some("checkout".into()),
                    value: stage
                        .estate
                        .allocation_before(id)
                        .unwrap_or(&step.object.desired)
                        .clone(),
                    restorable: true,
                },
            );
        }
    }
    let mut worker = FixtureWorker {
        objects,
        reject: west,
        revision: 0,
    };
    let mut store = FixtureJournal::default();
    // The first stage sends a small part of the traffic to the new version.
    rollout.advance(&mut worker, &mut store, GateDecision::Approve)?;
    let canary = worker.objects[&east].clone();
    // The second stage fails in the west. The library puts the east back to the first stage.
    let failure = rollout.advance(&mut worker, &mut store, GateDecision::Approve);
    assert!(
        matches!(failure, Err(bigip_control::estate::DeployError::ApplyFailed { pending, .. }) if pending.is_empty())
    );
    assert_eq!(rollout.mode(), Mode::RolledBack);
    assert_eq!(worker.objects[&east], canary);
    println!("west refused promotion; east canary restored");
    Ok(())
}

// Reads a recorded profile of an iRule, and the bytecode of a rule.
fn replay_profile() -> Result<(), Box<dyn Error>> {
    let scope = ReplayScope {
        virtual_path: "/Common/checkout_vs",
        rule: "/Common/checkout_branch",
        event: "HTTP_REQUEST",
    };
    let capture = replay(TRACE, &scope, RecordOrder::OldestFirst);
    assert!(!capture.opcode_stacks.is_empty());
    let listing = disassemble(BYTECODE.lines().next().ok_or("missing bytecode fixture")?)?;
    println!(
        "{} opcode stacks, build {}",
        capture.opcode_stacks.len(),
        listing.build
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    read_appliance_layers()?;
    preview_estate()?;
    rehearse_release()?;
    replay_profile()
}

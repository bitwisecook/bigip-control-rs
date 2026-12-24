// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A change that no single driver carries runs as ordered groups, each in
//! its own native transaction with its readback (layers.md "One object
//! across drivers" and "One path for an atomic switch").
//!
//! In the catalogue, REST carries each write that tmsh carries. So the test
//! wraps the REST codec to refuse pools, as a driver without that
//! capability does: the pool must go through tmsh, and the secret of the
//! monitor only goes through REST.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::ordered::{Driver, Ordered};
use bigip_adaptor::port::{ChangeSet, Outcome, Receipt, Recorder, Step, Transactions, Unit};
use bigip_adaptor::{Appliance, Batch, Bound, DeviceIdentity, ReadPlan, Source, Writes};
use bigip_call::secret::SecretToken;
use bigip_call::{Call, Class, Problem};
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::{Kind, ObjectRef, Observation, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const PROBE: &str = "/P/probe";

/// A REST codec that refuses every change of a pool.
struct NoPools(RestCodec<Device>);

impl Source for NoPools {
    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        self.0.identity(call)
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        self.0.read(call, plan)
    }
}

impl Transactions for NoPools {
    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
        if change
            .operations
            .iter()
            .any(|op| op.owner().kind == Kind::new("ltm/pool"))
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.units.field",
                "this driver cannot change a pool",
            ));
        }
        self.0.units(change)
    }

    fn arrange(
        &self,
        baselines: &BTreeMap<ObjectRef, Observation>,
        change: &ChangeSet,
        choices: &bigip_adaptor::cycle::Choices,
    ) -> Result<Vec<Unit>, Problem> {
        self.units(change)?;
        self.0.arrange(baselines, change, choices)
    }

    fn owns(&self, unit: &Unit) -> bool {
        self.0.owns(unit)
    }

    fn carries_secrets(&self) -> Result<(), Problem> {
        self.0.carries_secrets()
    }

    fn lock(
        &self,
        call: &Call,
        op: bigip_adaptor::lock::LockOp<'_>,
        key: &ObjectRef,
        token: &str,
        expiry: u64,
    ) -> Result<(), Problem> {
        self.0.lock(call, op, key, token, expiry)
    }

    fn holds(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<bool, Problem> {
        self.0.holds(call, key, token)
    }

    fn release_steps(&self, held: &[(ObjectRef, String)]) -> Result<Vec<Step>, Problem> {
        self.0.release_steps(held)
    }

    fn fence_epoch(&self, call: &Call, key: &ObjectRef) -> Result<Option<u64>, Problem> {
        self.0.fence_epoch(call, key)
    }

    fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        self.0.submit(call, unit, run, attempt, recorder)
    }

    fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        self.0.resolve(call, unit, run, attempt, receipt)
    }

    fn revoke(&self, call: &Call, unit: &Unit, receipt: Option<&Receipt>) -> Result<(), Problem> {
        self.0.revoke(call, unit, receipt)
    }

    fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.0.release(call, unit)
    }
}

fn device() -> Device {
    let device = Device::with_pool(POOL, &[(WEB1, 2), ("/P/web2:8443", 1)]).verified();
    device.add_monitor(PROBE, 5);
    device
}

fn resolver() -> Arc<dyn bigip_secrets::SecretResolver> {
    Arc::new(|lookup: &bigip_call::secret::SecretLookup| {
        Ok((lookup.location == "probe-v1").then(|| "dummy-one".to_owned().into()))
    })
}

/// tmsh first, then a REST driver that cannot change a pool.
fn appliance(device: &Device) -> Appliance {
    let tmsh = Arc::new(TmshCodec::new(device.clone()));
    let rest = Arc::new(NoPools(RestCodec::with_secrets(device.clone(), resolver())));
    let ordered = Arc::new(
        Ordered::new(vec![
            Driver {
                name: "tmsh".into(),
                source: tmsh.clone(),
                transactions: tmsh,
            },
            Driver {
                name: "rest".into(),
                source: rest.clone(),
                transactions: rest,
            },
        ])
        .unwrap(),
    );
    let writes = Writes {
        transactions: ordered.clone(),
        source: ordered.clone(),
    };
    Appliance::new("east-a", Bound::Codec(ordered), Some(writes))
}

fn edits() -> [Edit; 2] {
    [
        Edit::Set {
            key: pool(POOL),
            path: FieldPath::new(["members", WEB1, "ratio"]),
            value: Value::Integer(7),
        },
        Edit::Secret {
            key: ObjectRef::new("ltm/monitor/http", PROBE),
            path: FieldPath::new(["password"]),
            token: SecretToken::new("probe-v1").unwrap(),
            recorded: None,
        },
    ]
}

#[test]
fn a_change_that_no_driver_carries_alone_runs_as_ordered_groups() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let keys = [pool(POOL), ObjectRef::new("ltm/monitor/http", PROBE)];
    let view = appliance.load(&call, &keys).unwrap();
    let edits = edits();
    let preview = appliance.preview(&view, &edits);
    // The preview shows each group and its driver, in order.
    let groups: Vec<(&str, Vec<String>)> = preview
        .groups
        .iter()
        .map(|g| {
            let keys = g.keys.iter().map(ToString::to_string).collect();
            (g.driver.as_str(), keys)
        })
        .collect();
    assert_eq!(
        groups,
        [
            ("tmsh", vec![pool(POOL).to_string()]),
            (
                "rest",
                vec![ObjectRef::new("ltm/monitor/http", PROBE).to_string()]
            ),
        ]
    );
    // Without the approval of the program, the plan stops.
    let refused = preview.admit_ordered(false).unwrap_err();
    assert_eq!(refused.code, "bigip.plan.ordered");
    preview.admit_ordered(true).unwrap();

    let preview = appliance.qualify(&call, &preview, &edits).unwrap();
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-1", &preview, &edits).unwrap();
    // Two groups: the first before the switch, the second is the switch.
    let record = executor.status(&run).unwrap();
    assert_eq!(record.units.len(), 2, "{record:#?}");
    let commits = device.state().commits;
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    assert!(record.readback.is_some());
    // A lock on each key keeps the footprint of the plan apart from other
    // writers between the groups; then one native transaction for each
    // group. The switch gives up the locks.
    assert_eq!(device.state().commits, commits + 4);
    assert!(
        record
            .locks
            .iter()
            .all(|l| l.state == bigip_execution::LockState::Released),
        "{:?}",
        record.locks
    );
    assert_eq!(device.state().pools[POOL].members[WEB1].ratio, 7);
    assert_eq!(
        device.state().monitors[PROBE].password.as_deref(),
        Some("dummy-one")
    );
    // The tmsh group went first, and each group has its readback.
    let log = device.state().log.clone();
    let tmsh = log
        .iter()
        .position(|(m, c)| m == "TMSH" && c.contains("modify ltm pool"))
        .expect("the pool went through tmsh");
    let rest = log
        .iter()
        .position(|(m, p)| m == "PATCH" && p.contains("/mgmt/tm/ltm/monitor/http"))
        .expect("the monitor went through REST");
    assert!(tmsh < rest, "{log:?}");
    assert!(
        log[tmsh + 1..rest]
            .iter()
            .any(|(m, c)| m == "TMSH" && c.contains("list ltm pool") && c.contains("checkout")),
        "tmsh pool readback must precede the REST write: {log:?}"
    );
    assert!(
        log[rest + 1..]
            .iter()
            .any(|(m, p)| { m == "GET" && p.contains("/mgmt/tm/ltm/monitor/http/~P~probe") }),
        "the REST monitor write must have a readback: {log:?}"
    );
}

#[test]
fn a_refused_switch_preserves_the_prior_group_and_does_not_replay_either_write() {
    let device = device();
    device.state().refuse_passwords = true;
    let appliance = appliance(&device);
    let call = Call::new();
    let keys = [pool(POOL), ObjectRef::new("ltm/monitor/http", PROBE)];
    let view = appliance.load(&call, &keys).unwrap();
    let edits = edits();
    let preview = appliance.preview(&view, &edits);
    preview.admit_ordered(true).unwrap();
    let preview = appliance.qualify(&call, &preview, &edits).unwrap();
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("refused-switch", &preview, &edits).unwrap();

    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Refused, "{record:#?}");
    assert_eq!(record.done, 1);
    assert_eq!(record.switch, Some(1));
    assert!(record.readback.is_none());
    let (code, message) = record.cause.as_ref().unwrap();
    assert_eq!(code, "bigip.rest.400");
    assert!(message.starts_with("after 1 of 2 units committed:"));
    let left = format!("; not completed: change ltm monitor http {PROBE}");
    assert!(message.contains(&left), "{message}");
    assert!(!message.contains("dummy-one"));
    assert_eq!(record.locks.len(), keys.len());
    assert!(
        record
            .locks
            .iter()
            .all(|lock| lock.state == bigip_execution::LockState::Released)
    );

    let log = {
        let state = device.state();
        assert_eq!(state.pools[POOL].members[WEB1].ratio, 7);
        assert!(state.monitors[PROBE].password.is_none());
        state.log.clone()
    };
    let tmsh_writes: Vec<_> = log
        .iter()
        .enumerate()
        .filter(|(_, (method, command))| {
            method == "TMSH"
                && command.contains("modify ltm pool")
                && command.contains("submit cli transaction")
        })
        .map(|(index, _)| index)
        .collect();
    let rest_writes: Vec<_> = log
        .iter()
        .enumerate()
        .filter(|(_, (method, path))| {
            method == "PATCH" && path == "/mgmt/tm/ltm/monitor/http/~P~probe"
        })
        .map(|(index, _)| index)
        .collect();
    let ([tmsh], [rest]) = (tmsh_writes.as_slice(), rest_writes.as_slice()) else {
        panic!("expected one write from each driver: {log:?}");
    };
    assert!(tmsh < rest, "{log:?}");
    assert!(
        log[tmsh + 1..*rest]
            .iter()
            .any(|(method, command)| method == "TMSH"
                && command.contains("list ltm pool")
                && command.contains("checkout")),
        "tmsh pool readback must precede the refused REST switch: {log:?}"
    );

    let reopened = Executor::new(&store, &appliance);
    assert_eq!(reopened.drive(&call, &run).unwrap(), record);
    assert_eq!(device.state().log, log);
}

#[test]
fn a_change_that_one_driver_carries_has_no_groups() {
    let device = device();
    let tmsh = Arc::new(TmshCodec::new(device.clone()));
    let rest = Arc::new(RestCodec::with_secrets(device.clone(), resolver()));
    let ordered = Arc::new(
        Ordered::new(vec![
            Driver {
                name: "tmsh".into(),
                source: tmsh.clone(),
                transactions: tmsh,
            },
            Driver {
                name: "rest".into(),
                source: rest.clone(),
                transactions: rest,
            },
        ])
        .unwrap(),
    );
    let writes = Writes {
        transactions: ordered.clone(),
        source: ordered.clone(),
    };
    let appliance = Appliance::new("east-a", Bound::Codec(ordered), Some(writes));
    let call = Call::new();
    let keys = [pool(POOL), ObjectRef::new("ltm/monitor/http", PROBE)];
    let view = appliance.load(&call, &keys).unwrap();
    // tmsh is first, but only REST carries the secret, so REST carries the
    // whole change in one switch.
    let preview = appliance.preview(&view, &edits());
    assert!(preview.groups.is_empty(), "{:?}", preview.groups);
    assert!(
        preview
            .units_for_execution()
            .iter()
            .all(|u| u.route != "route:tmsh-transaction:1")
    );
}

/// tmsh takes no iRule in a transaction, so a change with one runs in steps.
#[test]
fn a_rule_over_tmsh_is_a_group_of_its_own() {
    const CODE: &str = "when HTTP_REQUEST {\n  set a 1\n}";
    let device = device();
    let codec = Arc::new(TmshCodec::new(device.clone()));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
    let call = Call::new();
    let rule = ObjectRef::new("ltm/rule", "/P/redirect");
    let edits = [
        Edit::Add {
            key: rule.clone(),
            fields: [("code".into(), CODE.into())].into(),
        },
        edits()[0].clone(),
    ];
    let view = appliance.load(&call, &[pool(POOL), rule.clone()]).unwrap();
    let preview = appliance.preview(&view, &edits);
    let groups: Vec<_> = preview
        .groups
        .iter()
        .map(|group| (group.driver.as_str(), group.keys.clone()))
        .collect();
    assert_eq!(
        groups,
        [("tmsh", vec![rule.clone()]), ("tmsh", vec![pool(POOL)])]
    );
    let refused = preview.admit_ordered(false).unwrap_err();
    assert!(refused.message.contains("/P/redirect"), "{refused}");

    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("rule", &preview, &edits).unwrap();
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    assert_eq!((record.done, record.switch), (1, Some(1)));
    let state = device.state();
    assert_eq!(state.gtm["ltm/rule"]["/P/redirect"]["apiAnonymous"], CODE);
    assert_eq!(state.pools[POOL].members[WEB1].ratio, 7);
}

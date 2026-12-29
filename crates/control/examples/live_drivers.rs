// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One device through two drivers, tmsh and then REST, against a live lab
//! device (layers.md "One object across drivers").
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device and runs
//! a script from its input, such as `ssh lab bash -s`. The example makes a
//! test partition, and deletes it at the end. It never saves the
//! configuration, and its secrets are dummy values.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_drivers -- JOURNAL_DIR
//! ```
//!
//! 1. A read through the ordered profile: the source of each field, and each
//!    field that the two drivers give differently.
//! 2. A change that tmsh carries alone goes through tmsh, the first driver.
//! 3. A change that only REST carries whole, a ratio and the secret of a
//!    monitor, goes through REST as one switch.
//! 4. A REST driver that cannot change a pool, as a driver without that
//!    capability: the same change runs as two ordered groups, tmsh and then
//!    REST, each with its readback. The plan stops until the program
//!    accepts the weaker guarantee.
//!
//! Each line of the output is one JSON record of a step.

#![expect(
    clippy::disallowed_methods,
    reason = "this program runs on a host with a clock and threads"
)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::lock::LockOp;
use bigip_adaptor::ordered::{self, Ordered};
use bigip_adaptor::port::{ChangeSet, Outcome, Receipt, Recorder, Step, Transactions, Unit};
use bigip_adaptor::{Appliance, Batch, Bound, DeviceIdentity, ReadPlan, Source, Writes};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::secret::SecretToken;
use bigip_control::transport::Connection;
use bigip_control::{
    Call, Class, Edit, FieldPath, Kind, ObjectRef, Observation, Problem, Value, pool,
};
use bigip_execution::{Executor, MemoryStore};
use serde_json::json;
use support::{CurlExchange, Shell, ShellTmsh, digest, error_json, record, tmsh};

const PARTITION: &str = "bigip_drivers_test";
const POOL: &str = "/bigip_drivers_test/checkout";
const PROBE: &str = "/bigip_drivers_test/probe";
const WEB1: &str = "/bigip_drivers_test/192.0.2.30:8080";
const WEB2: &str = "/bigip_drivers_test/192.0.2.31:8080";

fn setup(shell: &Shell) {
    let script = format!(
        "create auth partition {PARTITION}\n\
         create ltm monitor http {PROBE} interval 5 timeout 16\n\
         create ltm pool {POOL} members add {{ {WEB1} {{ ratio 2 }} {WEB2} {{ ratio 1 }} }}\n"
    );
    let (_, err) = tmsh(shell, &script);
    record("setup", json!({"stderr": err.trim()}));
}

fn teardown(shell: &Shell) {
    let (_, err, _) = shell
        .run(&format!(
            "tmsh -q -c 'cd /{PARTITION}; delete ltm pool all; delete ltm node all; delete ltm monitor http probe' 2>&1\n\
             for group in $(tmsh -q -c 'cd /{PARTITION}; list ltm data-group internal one-line' 2>/dev/null | awk '{{print $4}}'); do\n\
             tmsh -q delete ltm data-group internal /{PARTITION}/$group 2>&1\n\
             done\n\
             tmsh -q delete auth partition {PARTITION} 2>&1\n"
        ))
        .expect("shell");
    let (left, _, _) = shell
        .run(&format!(
            "tmsh -q list auth partition {PARTITION} 2>&1; tmsh -q -c 'cd /; list ltm data-group internal /*/* one-line' 2>&1 | grep -c bigip_fence_ || true\n"
        ))
        .expect("shell");
    record(
        "teardown",
        json!({"stderr": err.trim(), "left": left.trim()}),
    );
}

/// The ratio of a member and whether the monitor has a password, as tmsh
/// lists them.
fn state(shell: &Shell) -> serde_json::Value {
    let (pool, _) = tmsh(
        shell,
        &format!("list ltm pool {POOL} members {{ {WEB1} {{ ratio }} }}\n"),
    );
    let ratio = pool
        .lines()
        .find_map(|l| l.trim().strip_prefix("ratio "))
        .map(str::to_owned);
    let (monitor, _) = tmsh(shell, &format!("list ltm monitor http {PROBE} password\n"));
    let password = monitor
        .lines()
        .any(|l| l.trim().starts_with("password ") && l.trim() != "password none");
    json!({"ratio": ratio, "password": password})
}

/// A REST codec that refuses every change of a pool.
struct NoPools<C>(C);

impl<C: Source> Source for NoPools<C> {
    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        self.0.identity(call)
    }

    fn hardware(&self, call: &Call) -> Result<Option<String>, Problem> {
        self.0.hardware(call)
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        self.0.read(call, plan)
    }
}

impl<C: Transactions> Transactions for NoPools<C> {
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
        op: LockOp<'_>,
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

fn routes(preview: &bigip_control::Preview) -> Vec<String> {
    preview.units.iter().map(|u| u.route.clone()).collect()
}

/// 1. A read through the ordered profile.
fn read(call: &Call, device: &Device, probe: &ObjectRef) {
    // 1. A read: the source of each field, and the fields that the drivers
    // give differently.
    match device.load(call, &[pool(POOL), probe.clone()]) {
        Ok(view) => {
            let observations: Vec<_> = view
                .observations()
                .values()
                .map(|o| {
                    json!({"key": o.key.to_string(), "source": &*o.provenance.source,
                           "fields": o.fields.len(),
                           "joined": o.sources.iter().map(|(f, p)| json!([&**f, &*p.source])).collect::<Vec<_>>(),
                           "differences": o.differences.keys().map(|f| &**f).collect::<Vec<_>>()})
                })
                .collect();
            let differences: Vec<_> = view
                .differences()
                .iter()
                .map(|d| {
                    json!({"key": d.key.to_string(), "field": d.field, "kept": &*d.source.source,
                           "others": d.others.iter().map(|(p, _)| &*p.source).collect::<Vec<_>>()})
                })
                .collect();
            record(
                "read",
                json!({"observations": observations, "differences": differences}),
            );
        }
        Err(error) => record("read", json!({"error": error_json(&error)})),
    }
}

/// 2 and 3. A change that one driver carries whole.
fn whole(call: &Call, device: &Device, shell: &Shell, stamp: u128, probe: &ObjectRef) {
    let token = |n: &str| SecretToken::new(n).expect("token");
    // 2. A change that tmsh carries alone goes through tmsh.
    let mut tx = device.transaction(Some(&format!("drivers-tmsh-{stamp:x}")));
    tx.set(&pool(POOL), &["members", WEB1, "ratio"], Value::Integer(5));
    let preview = tx.load(call).map(|()| tx.preview());
    let outcome = tx.commit(call);
    record(
        "tmsh-first",
        json!({"routes": preview.as_ref().map(routes).ok(),
               "groups": preview.as_ref().map(|p| p.to_json()["groups"].clone()).ok(),
               "committed": outcome.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(),
               "error": outcome.as_ref().err().map(error_json),
               "state": state(shell)}),
    );

    // 3. A ratio and a secret: only REST carries the whole change, so REST
    // carries it as one switch.
    let mut tx = device.transaction(Some(&format!("drivers-rest-{stamp:x}")));
    tx.set(&pool(POOL), &["members", WEB1, "ratio"], Value::Integer(6));
    tx.secret(probe, &["password"], token("lab-probe-v1"));
    tx.accept_irreversible();
    let preview = tx.load(call).map(|()| tx.preview());
    let outcome = tx.commit(call);
    record(
        "rest-whole",
        json!({"routes": preview.as_ref().map(routes).ok(),
               "groups": preview.as_ref().map(|p| p.to_json()["groups"].clone()).ok(),
               "committed": outcome.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(),
               "error": outcome.as_ref().err().map(error_json),
               "state": state(shell)}),
    );
}

/// 4. Ordered groups, through a REST driver that cannot change a pool.
fn groups(
    call: &Call,
    exchange: &Arc<CurlExchange>,
    carrier: &Arc<ShellTmsh>,
    secrets: &Arc<dyn bigip_control::secret::SecretResolver>,
    shell: &Shell,
    stamp: u128,
    probe: &ObjectRef,
) {
    let token = |n: &str| SecretToken::new(n).expect("token");
    // 4. A REST driver that cannot change a pool: ordered groups.
    let tmsh_codec = Arc::new(TmshCodec::new(carrier.clone()));
    let rest_codec = Arc::new(NoPools(RestCodec::with_secrets(
        exchange.clone(),
        secrets.clone(),
    )));
    let ordered = Arc::new(
        Ordered::new(vec![
            ordered::Driver {
                name: "tmsh".into(),
                source: tmsh_codec.clone(),
                transactions: tmsh_codec,
            },
            ordered::Driver {
                name: "rest".into(),
                source: rest_codec.clone(),
                transactions: rest_codec,
            },
        ])
        .expect("drivers"),
    );
    let writes = Writes {
        transactions: ordered.clone(),
        source: ordered.clone(),
    };
    let appliance = Appliance::new("lab", Bound::Codec(ordered), Some(writes));
    let edits = [
        Edit::Set {
            key: pool(POOL),
            path: FieldPath::new(["members", WEB1, "ratio"]),
            value: Value::Integer(7),
        },
        Edit::Secret {
            key: probe.clone(),
            path: FieldPath::new(["password"]),
            token: token("lab-probe-v2"),
            recorded: None,
        },
    ];
    let groups = appliance
        .load(call, &[pool(POOL), probe.clone()])
        .map(|view| appliance.preview(&view, &edits));
    match groups {
        Ok(preview) => {
            let refused = preview.admit_ordered(false).err();
            let qualified = preview
                .admit_ordered(true)
                .and_then(|()| appliance.qualify(call, &preview, &edits));
            let store = MemoryStore::default();
            let executor = Executor::new(&store, &appliance);
            let run = qualified.and_then(|q| {
                let id = executor.admit(&format!("drivers-groups-{stamp:x}"), &q, &edits)?;
                executor.drive(call, &id)
            });
            record(
                "ordered-groups",
                json!({"groups": preview.to_json()["groups"].clone(),
                       "without-accept": refused.map(|p| p.code),
                       "state": run.as_ref().map(|r| format!("{:?}", r.state)).ok(),
                       "units": run.as_ref().map(|r| r.units.len()).ok(),
                       "attempts": run.as_ref().map(|r| r.attempts.iter().map(|a| json!({
                           "route": a.unit["route"].clone(),
                           "receipt": a.receipt.is_some(),
                       })).collect::<Vec<_>>()).ok(),
                       "error": run.as_ref().err().map(|p| json!({"code": p.code, "message": p.message})),
                       "state-after": state(shell)}),
            );
        }
        Err(problem) => record(
            "ordered-groups",
            json!({"error": {"code": problem.code, "message": problem.message}}),
        ),
    }
}

fn main() {
    let journal = std::env::args().nth(1).expect("a journal directory");
    let shell = Shell::from_env();
    let exchange = Arc::new(CurlExchange::new(shell.clone()));
    let carrier = Arc::new(ShellTmsh::new(shell.clone()));
    let call = Call::new();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let values = [
        ("lab-probe-v1", format!("dummy-{stamp:x}-a")),
        ("lab-probe-v2", format!("dummy-{stamp:x}-b")),
    ];
    let secrets: Arc<dyn bigip_control::secret::SecretResolver> =
        Arc::new(move |lookup: &bigip_control::secret::SecretLookup| {
            Ok(values
                .iter()
                .find(|(location, _)| *location == lookup.location)
                .map(|(_, value)| value.clone().into()))
        });
    let probe = ObjectRef::new("ltm/monitor/http", PROBE);

    record("config-before", json!(digest(&shell)));
    teardown(&shell);
    setup(&shell);

    let adaptor = Adaptor::open(
        [(
            "lab",
            Driver::from([
                Driver::from(TmshDriver::new(Connection::tmsh(carrier.clone()))),
                Driver::from(RestDriver::new(Connection::exchange(exchange.clone()))),
            ]),
        )],
        Providers::journal(&journal)
            .expect("journal")
            .secrets(secrets.clone()),
    )
    .expect("adaptor");
    let device = adaptor.device("lab").expect("device");

    read(&call, &device, &probe);
    whole(&call, &device, &shell, stamp, &probe);
    groups(&call, &exchange, &carrier, &secrets, &shell, stamp, &probe);

    teardown(&shell);
    record("config-after", json!(digest(&shell)));
}

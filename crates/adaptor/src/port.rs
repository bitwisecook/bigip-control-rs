// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The one port between execution and the adaptor. A program never sees it:
//! [`Unit`], [`Receipt`] and the commit path are private to the adaptor,
//! execution and the journal.

use bigip_call::{Call, Class, Problem};
use bigip_object::{ObjectRef, Observation, Value};
use bigip_planner::Operation;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

/// A change set for one device: the operations of the planner and the
/// baseline of each object that they change.
#[derive(Clone, Debug)]
pub struct ChangeSet {
    /// The baselines, one for each conflict key.
    pub baselines: Vec<Observation>,
    /// The semantic operations.
    pub operations: Vec<Operation>,
}

/// What a unit can promise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guarantee {
    /// One native transaction with a fence: at most one attempt commits.
    AtomicFenced,
    /// One native transaction without a fence.
    Atomic,
    /// Each step alone.
    PerStep,
}

impl Guarantee {
    /// The wire spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AtomicFenced => "atomic-fenced",
            Self::Atomic => "atomic",
            Self::PerStep => "per-step",
        }
    }
}

/// One member of the after-image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberImage {
    /// The full name.
    pub name: String,
    /// The ratio.
    pub ratio: i64,
    /// The session state, kept from the baseline when the program does not
    /// manage it.
    pub session: String,
}

/// The atomic group of one device, one path and one principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// The conflict key: the canonical object that the device stores.
    pub key: ObjectRef,
    /// The opaque route.
    pub route: String,
    /// The guarantee.
    pub guarantee: Guarantee,
    /// The revision of the baseline.
    pub baseline: Option<u64>,
    /// The digest of the whole projection that the codec writes.
    pub baseline_digest: String,
    /// The name of the fence data group, from the key and the baseline.
    pub fence: String,
    /// The after-image of the whole pool, which the codec writes.
    pub after: Vec<MemberImage>,
    /// The managed edits: member, field and value.
    pub managed: Vec<(String, String, Value)>,
    /// The value of each managed field in the baseline, for the inverse.
    pub before: Vec<Value>,
}

impl Unit {
    /// The partition of the unit.
    #[must_use]
    pub fn partition(&self) -> &str {
        let name = self.key.name.as_deref().unwrap_or("/Common/x");
        name.trim_start_matches('/')
            .split('/')
            .next()
            .unwrap_or("Common")
    }

    /// The stored form, for the journal.
    #[must_use]
    pub fn to_json(&self) -> Json {
        json!({
            "key": self.key.name.as_deref(), "route": self.route, "guarantee": self.guarantee.as_str(),
            "baseline": self.baseline, "baseline_digest": self.baseline_digest, "fence": self.fence,
            "after": self.after.iter().map(|m| json!([m.name, m.ratio, m.session])).collect::<Vec<_>>(),
            "managed": self.managed.iter().map(|(m, f, v)| json!([m, f, value_json(v)])).collect::<Vec<_>>(),
            "before": self.before.iter().map(value_json).collect::<Vec<_>>(),
        })
    }

    /// Reads the stored form.
    ///
    /// # Errors
    /// `integrity` for a record that does not parse.
    pub fn from_json(value: &Json) -> Result<Self, Problem> {
        let bad = || {
            Problem::new(
                Class::Integrity,
                "bigip.journal.unit",
                "the stored unit does not parse",
            )
        };
        let text = |v: &Json| v.as_str().map(str::to_owned).ok_or_else(bad);
        Ok(Self {
            key: ObjectRef::new(crate::POOL, &text(&value["key"])?),
            route: text(&value["route"])?,
            guarantee: match value["guarantee"].as_str() {
                Some("atomic-fenced") => Guarantee::AtomicFenced,
                Some("atomic") => Guarantee::Atomic,
                _ => Guarantee::PerStep,
            },
            baseline: value["baseline"].as_u64(),
            baseline_digest: text(&value["baseline_digest"])?,
            fence: text(&value["fence"])?,
            after: value["after"]
                .as_array()
                .ok_or_else(bad)?
                .iter()
                .map(|m| {
                    Ok(MemberImage {
                        name: text(&m[0])?,
                        ratio: m[1].as_i64().ok_or_else(bad)?,
                        session: text(&m[2])?,
                    })
                })
                .collect::<Result<_, Problem>>()?,
            managed: value["managed"]
                .as_array()
                .ok_or_else(bad)?
                .iter()
                .map(|m| Ok((text(&m[0])?, text(&m[1])?, json_value(&m[2]))))
                .collect::<Result<_, Problem>>()?,
            before: value["before"]
                .as_array()
                .ok_or_else(bad)?
                .iter()
                .map(json_value)
                .collect(),
        })
    }
}

/// A value in its stored form.
#[must_use]
pub fn value_json(value: &Value) -> Json {
    match value {
        Value::Integer(n) => json!(n),
        Value::Flag(b) => json!(b),
        other => json!(other.to_string()),
    }
}

/// A value from its stored form.
#[must_use]
pub fn json_value(value: &Json) -> Value {
    match value {
        Json::Number(n) => n
            .as_i64()
            .map_or_else(|| Value::Text(n.to_string().into()), Value::Integer),
        Json::Bool(b) => Value::Flag(*b),
        Json::String(s) => Value::Text(s.as_str().into()),
        other => Value::Text(other.to_string().into()),
    }
}

/// The digest of the baseline of a pool: its revision and each member with
/// the fields that a whole-pool write carries.
#[must_use]
pub fn baseline_digest(pool: &Observation) -> String {
    let mut hash = Sha256::new();
    hash.update(pool.key.to_string());
    hash.update(pool.provenance.revision.unwrap_or_default().to_be_bytes());
    for (name, member) in &pool.parts {
        hash.update(name.as_bytes());
        hash.update(member.field("ratio").to_string());
        hash.update(member.field("session").to_string());
    }
    hex::encode(hash.finalize())
}

/// What the driver knows about an attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Receipt {
    /// A REST transaction.
    Rest {
        /// Its ID.
        transaction: u64,
        /// True once the commit was sent, or possibly sent.
        commit_sent: bool,
    },
}

impl Receipt {
    /// The stored form.
    #[must_use]
    pub fn to_json(&self) -> Json {
        match self {
            Self::Rest {
                transaction,
                commit_sent,
            } => json!({"rest": {"transaction": transaction, "commit_sent": commit_sent}}),
        }
    }

    /// Reads the stored form.
    #[must_use]
    pub fn from_json(value: &Json) -> Option<Self> {
        let rest = value.get("rest")?;
        Some(Self::Rest {
            transaction: rest["transaction"].as_u64()?,
            commit_sent: rest["commit_sent"].as_bool()?,
        })
    }
}

/// The evidence of a readback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    /// The revision that the read saw.
    pub revision: Option<u64>,
    /// Later changes of fields of the unit, reported as drift.
    pub drift: Vec<String>,
}

/// The result of a submission or a resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// An attempt of this run committed.
    Committed {
        /// The attempt that won the fence.
        attempt: String,
        /// The readback.
        readback: Evidence,
    },
    /// The desired state is there, but this run did not make it.
    Satisfied {
        /// The readback.
        readback: Evidence,
    },
    /// Nothing took effect.
    NotCommitted {
        /// The cause.
        cause: Problem,
    },
    /// The device examined the change and refused it.
    Refused {
        /// The native refusal.
        problem: Problem,
    },
    /// An attempt of a different run committed the fence.
    LostRace {
        /// The winning attempt.
        winner: String,
    },
    /// An effect was possibly applied.
    InDoubt {
        /// The receipt.
        receipt: Option<Receipt>,
        /// The last cause.
        cause: Problem,
    },
}

/// Records a receipt before the next native step. Execution implements it
/// with its durable store.
pub trait Recorder {
    /// Records the receipt of the attempt.
    ///
    /// # Errors
    /// The problem of the store. The codec sends nothing more after it.
    fn receipt(&self, attempt: &str, receipt: &Receipt) -> Result<(), Problem>;
}

/// The writes of one device, through the codecs. Execution calls it for each
/// attempt, and never names a driver.
pub trait Transactions: Send + Sync {
    /// Divides a change set into units. Pure.
    ///
    /// # Errors
    /// `invalid` or `unsupported` for a change that no route can carry.
    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem>;

    /// Takes a lock for the key.
    ///
    /// # Errors
    /// `unsupported` until locks are built.
    fn lock(&self, _call: &Call, _key: &ObjectRef, _token: &str) -> Result<(), Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.lock.unsupported",
            "locks are not built yet",
        ))
    }

    /// Renews a lock.
    ///
    /// # Errors
    /// As [`Self::lock`].
    fn renew(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<(), Problem> {
        self.lock(call, key, token)
    }

    /// Releases a lock.
    ///
    /// # Errors
    /// As [`Self::lock`].
    fn unlock(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<(), Problem> {
        self.lock(call, key, token)
    }

    /// Stages content by digest. Idempotent.
    ///
    /// # Errors
    /// The problem of the driver.
    fn stage(&self, _call: &Call, _unit: &Unit) -> Result<(), Problem> {
        Ok(())
    }

    /// Validates and commits the unit one time. It records each receipt
    /// before the next step.
    fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome;

    /// Finds the outcome of an attempt. It never sends a change.
    fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome;

    /// Makes sure that the old attempt cannot commit.
    ///
    /// # Errors
    /// The problem of the driver.
    fn revoke(&self, call: &Call, unit: &Unit, receipt: Option<&Receipt>) -> Result<(), Problem>;

    /// Removes the fence and the staged content.
    ///
    /// # Errors
    /// The problem of the driver.
    fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem>;
}

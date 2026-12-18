// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the iControl REST driver.
//!
//! It encodes a change of a pool member as a write of the whole pool, so the
//! physical footprint is the pool. Each unit has a fence: a data group whose
//! name comes from the pool and the digest of its baseline, created in the
//! same transaction as the change.

use std::sync::Arc;

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_rest::{RestDriver, rest_name};
use bigip_object::{Kind, ObjectRef, Value};
use bigip_transport::HttpExchange;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

mod reply;

pub use reply::{ReplyError, read_object};

use crate::port::{
    ChangeSet, Evidence, Guarantee, MemberImage, Outcome, Receipt, Recorder, Transactions, Unit,
    baseline_digest,
};
use crate::{Batch, DeviceIdentity, Native, POOL, ReadPlan, Source};

/// The route of a whole-pool write through a fenced REST transaction.
pub const ROUTE: &str = "route:ltm-pool-replace:1";
/// The message ID of "already exists".
const EXISTS: &str = "01020066";

/// The REST codec over one exchange.
#[derive(Debug)]
pub struct RestCodec<E> {
    driver: Arc<RestDriver<E>>,
}

impl<E> Clone for RestCodec<E> {
    fn clone(&self) -> Self {
        Self {
            driver: Arc::clone(&self.driver),
        }
    }
}

impl<E: HttpExchange> RestCodec<E> {
    /// A codec over the exchange.
    pub fn new(exchange: E) -> Self {
        Self {
            driver: Arc::new(RestDriver::new(exchange)),
        }
    }

    /// The driver.
    #[must_use]
    pub fn driver(&self) -> &RestDriver<E> {
        &self.driver
    }

    fn pool_path(name: &str) -> String {
        Self::object_path(&pool(name))
    }

    /// The path of an object, with its subcollections.
    fn object_path(key: &ObjectRef) -> String {
        let name = key.name.as_deref().unwrap_or_default();
        format!("/mgmt/tm/{}/{}", key.kind.path(), rest_name(name))
    }

    fn fence_path(unit: &Unit) -> String {
        format!(
            "/mgmt/tm/ltm/data-group/internal/{}",
            rest_name(&format!("/{}/{}", unit.partition(), unit.fence))
        )
    }

    /// The native body of the whole-pool write, for display and for the
    /// transaction.
    #[must_use]
    pub fn body(unit: &Unit) -> Json {
        // The native names come from the REST part of the catalogue.
        let schema = crate::schema();
        let rest = |kind: &str, field: &str| {
            schema
                .get(&bigip_object::Kind::new(kind))
                .and_then(|known| known.get(field))
                .map_or_else(|| field.to_owned(), |field| field.rest.to_string())
        };
        let (ratio, session) = (rest(crate::MEMBER, "ratio"), rest(crate::MEMBER, "session"));
        let members = unit.after.iter().map(|m| {
            let mut member = serde_json::Map::new();
            member.insert("name".into(), json!(m.name));
            member.insert(ratio.clone(), json!(m.ratio));
            member.insert(session.clone(), json!(m.session));
            Json::Object(member)
        });
        json!({ rest(crate::POOL, "members"): members.collect::<Vec<_>>() })
    }

    /// Reads the fence: the attempt and the run in its record.
    fn read_fence(&self, call: &Call, unit: &Unit) -> Result<Option<(String, String)>, Problem> {
        match self.driver.get(call, &Self::fence_path(unit)) {
            Ok(reply) => Ok(reply["records"]
                .as_array()
                .and_then(|r| r.first())
                .map(|r| {
                    (
                        r["name"].as_str().unwrap_or_default().to_owned(),
                        r["data"].as_str().unwrap_or_default().to_owned(),
                    )
                })),
            Err(problem) if problem.class == Class::NotFound => Ok(None),
            Err(problem) => Err(problem),
        }
    }

    /// Reads the pool again and compares it with the after-image.
    fn verify(&self, call: &Call, unit: &Unit, attempt: &str) -> Outcome {
        let reply = match self.driver.get(
            call,
            &format!(
                "{}?expandSubcollections=true",
                Self::pool_path(unit.key.name.as_deref().unwrap_or_default())
            ),
        ) {
            Ok(reply) => reply,
            Err(cause) => {
                return Outcome::InDoubt {
                    receipt: None,
                    cause,
                };
            }
        };
        let native = match native(&key_kind(unit), &reply) {
            Ok(native) => native,
            Err(cause) => {
                return Outcome::InDoubt {
                    receipt: None,
                    cause,
                };
            }
        };
        let mut drift = Vec::new();
        for (member, field, value) in &unit.managed {
            let now = native
                .input
                .parts
                .iter()
                .find(|p| p.name.as_deref() == Some(member))
                .and_then(|p| p.words.get(field.as_str()));
            if now.map(AsRef::as_ref) != Some(value.to_string().as_str()) {
                drift.push(format!("{member}.{field}"));
            }
        }
        Outcome::Committed {
            attempt: attempt.into(),
            readback: Evidence {
                revision: native.revision,
                drift,
            },
        }
    }

    /// The outcome from the fence, after a commit whose result is not known.
    fn by_fence(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<Receipt>,
        cause: Problem,
    ) -> Outcome {
        match self.read_fence(call, unit) {
            Ok(Some((winner, winner_run))) if winner == attempt || winner_run == run => {
                self.verify(call, unit, &winner)
            }
            Ok(Some((winner, _))) => Outcome::LostRace { winner },
            Ok(None) => Outcome::InDoubt { receipt, cause },
            Err(problem) => Outcome::InDoubt {
                receipt,
                cause: problem,
            },
        }
    }
}

fn key_kind(unit: &Unit) -> bigip_object::Kind {
    unit.key.kind.clone()
}

/// The native record of one REST reply that has its subcollections expanded,
/// with model field names. The revision is the highest generation of the
/// object and of its parts.
///
/// # Errors
/// `invalid` for a reply that does not fit the catalogue.
pub fn native(kind: &bigip_object::Kind, reply: &Json) -> Result<Native, Problem> {
    let input = read_object(kind, reply, crate::schema())
        .map_err(|error| Problem::new(Class::Invalid, "bigip.rest.reply", error.to_string()))?;
    let parts = reply.as_object().into_iter().flatten();
    let parts = parts.filter(|(key, _)| key.ends_with("Reference"));
    let parts = parts
        .filter_map(|(_, value)| value["items"].as_array())
        .flatten();
    let revision = parts
        .filter_map(|part| part["generation"].as_u64())
        .chain(reply["generation"].as_u64())
        .max();
    Ok(Native { input, revision })
}

impl<E: HttpExchange> Source for RestCodec<E> {
    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        let reply = self.driver.get(call, "/mgmt/tm/sys/version")?;
        let entries = reply["entries"]
            .as_object()
            .and_then(|e| e.values().next())
            .map(|e| &e["nestedStats"]["entries"]);
        let field = |name: &str| {
            entries
                .and_then(|e| e[name]["description"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        Ok(DeviceIdentity {
            version: field("Version"),
            build: field("Build"),
        })
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let mut batch = Batch {
            inputs: vec![],
            absent: vec![],
            source: "rest".into(),
            complete: true,
            supplied: true,
            reach: crate::Reach::Kinds,
        };
        for key in &plan.names {
            match self.driver.get(
                call,
                &format!("{}?expandSubcollections=true", Self::object_path(key)),
            ) {
                Ok(reply) => batch.inputs.push(native(&key.kind, &reply)?),
                Err(problem) if problem.class == Class::NotFound => batch.absent.push(key.clone()),
                Err(problem) => return Err(problem.operation("adaptor.load")),
            }
        }
        for kind in &plan.kinds {
            let kinds = match kind.as_str().strip_suffix(" *") {
                Some(family) => self.family(call, family)?,
                None => vec![kind.clone()],
            };
            for kind in kinds {
                for item in self.collection(call, &kind)? {
                    batch.inputs.push(native(&kind, &item)?);
                }
            }
        }
        Ok(batch)
    }
}

/// The size of a page of a collection.
const PAGE: usize = 500;

fn unreadable(what: String) -> Problem {
    Problem::new(Class::Invalid, "bigip.rest.reply", what).operation("adaptor.load")
}

impl<E: HttpExchange> RestCodec<E> {
    /// The kinds in a family, such as each type of monitor.
    fn family(&self, call: &Call, family: &str) -> Result<Vec<Kind>, Problem> {
        let path = format!("/mgmt/tm/{}", family.replace(' ', "/"));
        let reply = self.driver.get(call, &path)?;
        let mut kinds = vec![];
        for item in reply["items"].as_array().into_iter().flatten() {
            let link = item.pointer("/reference/link").and_then(Json::as_str);
            let last = link
                .and_then(|link| link.split('?').next()?.rsplit_once(&format!("{path}/")))
                .map(|(_, last)| last)
                .filter(|last| {
                    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
                    !last.is_empty() && last.chars().all(plain)
                });
            let last =
                last.ok_or_else(|| unreadable(format!("{path} lists an unexpected address")))?;
            kinds.push(Kind::new(&format!("{family} {last}")));
        }
        Ok(kinds)
    }

    /// Every item of a collection. Each page is asked for by number, so each
    /// request expands the subcollections: a page without them looks the same
    /// as pools that have no members.
    fn collection(&self, call: &Call, kind: &Kind) -> Result<Vec<Json>, Problem> {
        let words: Vec<_> = kind.as_str().split(' ').collect();
        let last = words.last().copied().unwrap_or_default();
        let state = format!("tm:{}:{last}collectionstate", words.join(":"));
        let mut items: Vec<Json> = vec![];
        loop {
            let path = format!(
                "/mgmt/tm/{}?expandSubcollections=true&%24top={PAGE}&%24skip={}",
                kind.path(),
                items.len()
            );
            let mut reply = self.driver.get(call, &path)?;
            if reply["kind"] != state.as_str() {
                return Err(unreadable(format!("{kind}: the reply is not a page")));
            }
            let page = match reply.get_mut("items").map(Json::take) {
                Some(Json::Array(page)) => page,
                None => vec![],
                Some(_) => return Err(unreadable(format!("{kind}: a page has no list of items"))),
            };
            // Without this test, a device that ignores `$skip` never stops.
            if page.first().is_some_and(|first| items.contains(first)) {
                return Err(unreadable(format!("{kind}: the same page came again")));
            }
            let count = page.len();
            items.extend(page);
            match reply["totalItems"].as_u64() {
                Some(total) if items.len() as u64 == total => return Ok(items),
                Some(total) if count > 0 && (items.len() as u64) < total => {}
                None if count < PAGE => return Ok(items),
                None => {}
                _ => return Err(unreadable(format!("{kind}: the pages do not add up"))),
            }
        }
    }
}

/// Makes the units of a change: one for each pool, with a fence.
///
/// # Errors
/// `invalid` for an operation on an object without a baseline.
pub fn units(change: &ChangeSet, route: &str) -> Result<Vec<Unit>, Problem> {
    let mut out = Vec::new();
    for pool in &change.baselines {
        let mut after: Vec<MemberImage> = pool
            .parts
            .iter()
            .map(|(name, member)| MemberImage {
                name: name.to_string(),
                ratio: match member.field("ratio").value() {
                    Some(Value::Integer(n)) => *n,
                    _ => 1,
                },
                session: member
                    .field("session")
                    .value()
                    .map_or_else(|| "user-enabled".into(), ToString::to_string),
            })
            .collect();
        let mut managed = Vec::new();
        let mut before = Vec::new();
        for op in change
            .operations
            .iter()
            .filter(|op| op.target.parent.as_deref() == Some(&pool.key))
        {
            let member = op.target.name.as_deref().unwrap_or_default();
            let image = after.iter_mut().find(|m| m.name == member).ok_or_else(|| {
                Problem::new(
                    Class::Invalid,
                    "bigip.units.member",
                    format!("{member} is not in the baseline"),
                )
                .target(pool.key.to_string())
            })?;
            match (op.field.as_ref(), &op.value) {
                ("ratio", Value::Integer(n)) => image.ratio = *n,
                ("session", value) => image.session = value.to_string(),
                (field, _) => {
                    return Err(Problem::new(
                        Class::Unsupported,
                        "bigip.units.field",
                        format!("no codec writes {field}"),
                    ));
                }
            }
            managed.push((member.to_owned(), op.field.to_string(), op.value.clone()));
            before.push(op.inverse.clone());
        }
        if managed.is_empty() {
            continue;
        }
        let digest = baseline_digest(pool);
        let fence = format!(
            "bigip_fence_{}",
            &hex::encode(Sha256::digest(format!("{}|{digest}", pool.key)))[..16]
        );
        out.push(Unit {
            key: pool.key.clone(),
            route: route.into(),
            guarantee: Guarantee::AtomicFenced,
            baseline: pool.provenance.revision,
            baseline_digest: digest,
            fence,
            after,
            managed,
            before,
        });
    }
    Ok(out)
}

impl<E: HttpExchange> Transactions for RestCodec<E> {
    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
        units(change, ROUTE)
    }

    fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_committed = |cause: Problem| Outcome::NotCommitted { cause };
        let transaction = match self.driver.begin(call) {
            Ok(id) => id,
            Err(cause) => return not_committed(cause.operation("adaptor.submit")),
        };
        let mut receipt = Receipt::Rest {
            transaction,
            commit_sent: false,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            let _ = self.driver.discard(call, transaction);
            return not_committed(cause);
        }
        let fence = json!({"name": unit.fence, "partition": unit.partition(), "type": "string",
                           "records": [{"name": attempt, "data": run}]});
        let pool = Self::pool_path(unit.key.name.as_deref().unwrap_or_default());
        for (method, path, body) in [
            ("POST", "/mgmt/tm/ltm/data-group/internal".to_owned(), fence),
            ("PATCH", pool, Self::body(unit)),
        ] {
            if let Err(cause) = self.driver.queue(call, transaction, method, &path, &body) {
                // Nothing commits without the commit, so the transaction is abandoned.
                let _ = self.driver.discard(call, transaction);
                return not_committed(cause.operation("adaptor.submit"));
            }
        }
        receipt = Receipt::Rest {
            transaction,
            commit_sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            let _ = self.driver.discard(call, transaction);
            return not_committed(cause);
        }
        match self.driver.commit(call, transaction) {
            Ok(state) if state.state == "COMPLETED" => self.verify(call, unit, attempt),
            Ok(state) => Outcome::InDoubt {
                receipt: Some(receipt),
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.commit.pending",
                    format!("the transaction is {}", state.state),
                )
                .delivered(Delivery::Answered),
            },
            Err(cause) if cause.delivery == Delivery::NotSent => not_committed(cause),
            Err(cause) if cause.delivery == Delivery::MaybeDelivered => Outcome::InDoubt {
                receipt: Some(receipt),
                cause,
            },
            Err(cause)
                if cause.native.message_id.as_deref() == Some(EXISTS)
                    && cause
                        .native
                        .text
                        .as_deref()
                        .is_some_and(|t| t.contains(&unit.fence)) =>
            {
                self.by_fence(call, unit, run, attempt, Some(receipt), cause)
            }
            Err(problem) => Outcome::Refused { problem },
        }
    }

    fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(&Receipt::Rest {
            transaction,
            commit_sent,
        }) = receipt
        else {
            return Outcome::NotCommitted {
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.attempt.not-sent",
                    "the attempt has no receipt",
                ),
            };
        };
        if !commit_sent {
            let _ = self.driver.discard(call, transaction);
            return Outcome::NotCommitted {
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.attempt.not-sent",
                    "the commit was not sent",
                ),
            };
        }
        let lost = Problem::new(
            Class::Unavailable,
            "bigip.commit.unknown",
            "the commit was possibly delivered",
        )
        .delivered(Delivery::MaybeDelivered);
        match self.driver.transaction(call, transaction) {
            Ok(state) if state.state == "COMPLETED" => self.verify(call, unit, attempt),
            Ok(state) if state.state == "FAILED" => match self.read_fence(call, unit) {
                Ok(Some((winner, winner_run))) if winner_run != run => Outcome::LostRace { winner },
                _ => Outcome::Refused {
                    problem: Problem::new(
                        Class::Refused,
                        "bigip.commit.failed",
                        state.failure.unwrap_or_default(),
                    ),
                },
            },
            Ok(_) => Outcome::InDoubt {
                receipt: receipt.cloned(),
                cause: lost,
            },
            Err(problem) if problem.class == Class::NotFound => {
                self.by_fence(call, unit, run, attempt, receipt.cloned(), lost)
            }
            Err(cause) => Outcome::InDoubt {
                receipt: receipt.cloned(),
                cause,
            },
        }
    }

    fn revoke(&self, call: &Call, _unit: &Unit, receipt: Option<&Receipt>) -> Result<(), Problem> {
        match receipt {
            Some(Receipt::Rest { transaction, .. }) => {
                match self.driver.discard(call, *transaction) {
                    Err(problem) if problem.class != Class::NotFound => Err(problem),
                    _ => Ok(()),
                }
            }
            None => Ok(()),
        }
    }

    fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        let request = bigip_transport::HttpRequest::new("DELETE", Self::fence_path(unit));
        match self
            .driver
            .send(call, &request, bigip_call::RetryClass::Idempotent)
        {
            Err(problem) if problem.class != Class::NotFound => Err(problem),
            _ => Ok(()),
        }
    }
}

/// The key of a pool.
#[must_use]
pub fn pool(name: &str) -> ObjectRef {
    ObjectRef::new(POOL, name)
}

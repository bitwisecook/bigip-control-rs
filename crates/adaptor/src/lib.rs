// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The adaptor binds drivers to the model.
//!
//! A **codec** joins one driver to the adaptor. It implements [`Source`] for
//! reads and [`port::Transactions`] for writes. A source of the customer can
//! implement [`ObservationSource`] instead, and enters after the codec. Every
//! source ends in the same [`Observation`] records, through one normaliser, so
//! a view does not know its source.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_call::{Call, Class, Problem};
use bigip_object::{
    FieldState, Input, ObjectRef, Observation, Presence, Provenance, UnreadReason, Value,
};

pub mod appliance;
pub mod archive;
pub mod port;
pub mod preview;
pub mod rest;
pub mod tmsh;

pub use appliance::{Appliance, Capability, Writes};
pub use preview::{Preview, UnitPreview};

/// The kind of a pool, in catalogue form.
pub const POOL: &str = "ltm/pool";
/// The kind of a pool member, a part of its pool.
pub const MEMBER: &str = "ltm/pool/members";
/// The version of the pack that gives defaults.
pub const PACK: &str = "ltm-1";

/// The identity of a device, as a source proved it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceIdentity {
    /// The version, such as `21.1.0.4`.
    pub version: String,
    /// The build, such as `0.0.3`.
    pub build: String,
}

/// What a read asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadPlan {
    /// The keys to read.
    pub names: Vec<ObjectRef>,
}

/// One native object that a codec read, before normalisation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Native {
    /// The record, with model field names.
    pub input: Input,
    /// The revision of the object and of each part, where the source has one.
    pub revision: Option<u64>,
}

/// What one read of a source gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    /// The native records.
    pub inputs: Vec<Native>,
    /// The keys that the read proved absent.
    pub absent: Vec<ObjectRef>,
    /// The name of the source, for provenance.
    pub source: String,
    /// True when each object was read with every part.
    pub complete: bool,
}

/// Reads native data for the adaptor. A codec implements it over a driver.
pub trait Source: Send + Sync {
    /// The identity of the device.
    ///
    /// # Errors
    /// The problem of the driver.
    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem>;

    /// Reads the plan.
    ///
    /// # Errors
    /// The problem of the driver.
    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem>;
}

/// A source of the customer that gives canonical observations, such as a
/// cache, a collector or an inventory. It only reads.
pub trait ObservationSource: Send + Sync {
    /// The name, for provenance.
    fn name(&self) -> &str;

    /// Observes each key: present, absent, or unknown with a reason.
    ///
    /// # Errors
    /// A problem with its class. An unknown class is never retryable.
    fn observe(&self, call: &Call, keys: &[ObjectRef]) -> Result<Vec<Observation>, Problem>;
}

/// The one normaliser: native records to observations, with defaults from the
/// pack. Every source passes through it, so equal data gives equal facts.
#[must_use]
pub fn normalise(authority: &str, batch: &Batch) -> Vec<Observation> {
    let mut out = Vec::new();
    for native in &batch.inputs {
        let provenance = Provenance {
            source: batch.source.as_str().into(),
            revision: native.revision,
            complete: batch.complete,
        };
        let key = ObjectRef::new(POOL, native.input.name.as_deref().unwrap_or_default());
        let mut pool = Observation::present(authority, key.clone(), provenance.clone());
        for part in &native.input.parts {
            let name = part.name.as_deref().unwrap_or_default();
            let mut member = Observation::present(
                authority,
                key.clone().part(MEMBER, name),
                provenance.clone(),
            );
            member.fields.insert(
                "ratio".into(),
                match part.words.get("ratio") {
                    Some(text) => text
                        .parse::<i64>()
                        .map_or_else(|_| FieldState::Opaque(text.clone()), FieldState::explicit),
                    None => FieldState::default_value(1, PACK),
                },
            );
            member.fields.insert(
                "session".into(),
                match part.words.get("session") {
                    Some(text) => FieldState::explicit(Value::Text(text.clone())),
                    None => FieldState::default_value(Value::Text("user-enabled".into()), PACK),
                },
            );
            pool.parts.insert(name.into(), member);
        }
        out.push(pool);
    }
    for key in &batch.absent {
        let provenance = Provenance {
            source: batch.source.as_str().into(),
            revision: None,
            complete: batch.complete,
        };
        let mut absent = Observation::present(authority, key.clone(), provenance);
        absent.presence = Presence::Absent;
        out.push(absent);
    }
    out
}

/// Checks an observation of a customer against the catalogue: the kind, the
/// key and each field and its value type.
///
/// # Errors
/// `invalid` with the field path.
pub fn check(observation: &Observation) -> Result<(), Problem> {
    let bad = |what: String| {
        Err(
            Problem::new(Class::Invalid, "bigip.observation.invalid", what)
                .target(observation.key.to_string()),
        )
    };
    if observation.key.kind.path() != POOL {
        return bad(format!(
            "{} is not a catalogued kind of this slice",
            observation.key.kind.path()
        ));
    }
    for (name, member) in &observation.parts {
        if member.key.kind.path() != MEMBER || member.key.name.as_deref() != Some(name.as_ref()) {
            return bad(format!("the part {name} has the wrong key"));
        }
        for (field, state) in &member.fields {
            match (field.as_ref(), state.value()) {
                ("ratio", Some(Value::Integer(_)) | None)
                | ("session", Some(Value::Text(_)) | None) => {}
                ("ratio" | "session", Some(other)) => {
                    return bad(format!("{name}.{field} has the wrong type: {other}"));
                }
                (other, _) => return bad(format!("{other} is not a field of {MEMBER}")),
            }
        }
    }
    Ok(())
}

/// The observations of one load, keyed by object. A view never changes, and
/// access to it does no I/O.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    authority: String,
    objects: Arc<BTreeMap<ObjectRef, Observation>>,
}

impl View {
    /// A view of the observations.
    #[must_use]
    pub fn new(authority: &str, observations: Vec<Observation>) -> Self {
        let objects = observations
            .into_iter()
            .map(|o| (o.key.clone(), o))
            .collect();
        Self {
            authority: authority.into(),
            objects: Arc::new(objects),
        }
    }

    /// The authority.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The observation of a key.
    #[must_use]
    pub fn get(&self, key: &ObjectRef) -> Option<&Observation> {
        self.objects.get(key)
    }

    /// Every observation.
    #[must_use]
    pub fn observations(&self) -> &BTreeMap<ObjectRef, Observation> {
        &self.objects
    }

    /// True when both give the same facts, whatever their sources.
    #[must_use]
    pub fn same_facts(&self, other: &Self) -> bool {
        self.objects.len() == other.objects.len()
            && self
                .objects
                .iter()
                .all(|(key, o)| other.objects.get(key).is_some_and(|p| p.same_facts(o)))
    }
}

/// The bound sources of one device.
#[derive(Clone)]
pub enum Bound {
    /// A codec over a driver.
    Codec(Arc<dyn Source>),
    /// A source of the customer.
    Observations(Arc<dyn ObservationSource>),
}

impl std::fmt::Debug for Bound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Codec(_) => f.write_str("Bound::Codec"),
            Self::Observations(source) => write!(f, "Bound::Observations({})", source.name()),
        }
    }
}

/// Loads keys through a bound source.
///
/// # Errors
/// The problem of the source, or `invalid` for an observation that the
/// catalogue refuses.
pub fn load(
    call: &Call,
    authority: &str,
    bound: &Bound,
    keys: &[ObjectRef],
) -> Result<View, Problem> {
    let observations = match bound {
        Bound::Codec(source) => normalise(
            authority,
            &source.read(
                call,
                &ReadPlan {
                    names: keys.to_vec(),
                },
            )?,
        ),
        Bound::Observations(source) => {
            let observations = source.observe(call, keys)?;
            for observation in &observations {
                check(observation)?;
            }
            observations
        }
    };
    Ok(View::new(authority, observations))
}

/// An observation that no source could give.
#[must_use]
pub fn unknown(authority: &str, key: ObjectRef, source: &str, reason: UnreadReason) -> Observation {
    let mut observation = Observation::present(
        authority,
        key,
        Provenance {
            source: source.into(),
            revision: None,
            complete: false,
        },
    );
    observation.presence = Presence::Unknown(reason);
    observation
}

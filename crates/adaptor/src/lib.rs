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
use std::sync::{Arc, OnceLock};

use bigip_call::{Call, Class, Problem};
use bigip_object::catalogue::Catalogue;
use bigip_object::{
    Field, FieldState, Form, Input, KindSchema, ObjectRef, Observation, Origin, Presence,
    Provenance, Schema, UnreadReason, Value,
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

/// The compiled catalogue: every part, from the packs of bigip-catalogue and
/// the inputs in `catalogue/` of this repository.
///
/// # Panics
/// Never: the build compiles and checks it.
#[must_use]
pub fn catalogue() -> &'static Catalogue {
    static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
    CATALOGUE.get_or_init(|| {
        let text = include_str!(concat!(env!("OUT_DIR"), "/bigip.catalogue"));
        Catalogue::parse(text).expect("the build compiles the catalogue")
    })
}

/// The schema of the adaptor, from the catalogue: the reviewed fields of the
/// reviewed kinds, and the captured fields of every other catalogued kind.
#[must_use]
pub fn schema() -> &'static Schema {
    static SCHEMA: OnceLock<Schema> = OnceLock::new();
    SCHEMA.get_or_init(|| catalogue().schema())
}

/// The field that holds the code of a kind with code, such as an iRule.
pub const CODE: &str = "code";

/// The one normaliser: native records to observations, with defaults from the
/// pack. Every source passes through it, so equal data gives equal facts.
#[must_use]
pub fn normalise(authority: &str, batch: &Batch) -> Vec<Observation> {
    let schema = schema();
    let provenance = |revision| Provenance {
        source: batch.source.as_str().into(),
        revision,
        complete: batch.complete,
    };
    let mut out = Vec::new();
    for native in &batch.inputs {
        let input = &native.input;
        let key = ObjectRef::new(
            input.kind.clone(),
            input.name.as_deref().unwrap_or_default(),
        );
        out.push(observe(
            authority,
            &key,
            input,
            schema,
            &provenance(native.revision),
        ));
    }
    for key in &batch.absent {
        let mut absent = Observation::present(authority, key.clone(), provenance(None));
        absent.presence = Presence::Absent;
        out.push(absent);
    }
    out
}

/// The observation of one native record and its parts.
fn observe(
    authority: &str,
    key: &ObjectRef,
    input: &Input,
    schema: &Schema,
    provenance: &Provenance,
) -> Observation {
    let mut observation = Observation::present(authority, key.clone(), provenance.clone());
    let Some(known) = schema.get(&input.kind) else {
        return observation;
    };
    for field in &known.fields {
        let name = field.name.as_ref();
        let state = match &field.form {
            Form::Parts(kind) => {
                for part in &input.parts {
                    let part_name = part.name.as_deref().unwrap_or_default();
                    let part_key = key.clone().part(kind.clone(), part_name);
                    let part = observe(authority, &part_key, part, schema, provenance);
                    observation.parts.insert(part_name.into(), part);
                }
                continue;
            }
            Form::Links(_) if input.lists.contains_key(name) => {
                let names = input.lists[name]
                    .iter()
                    .map(|name| Value::Text(name.clone()));
                FieldState::explicit(Value::List(names.collect()))
            }
            _ => match input.words.get(name) {
                Some(text) => state_of(field, text),
                // A part such as a pool member is named after its node.
                None if known.named_after.as_deref() == Some(name) => {
                    let named = input
                        .name
                        .as_deref()
                        .and_then(bigip_object::name::split_port);
                    named.map_or(FieldState::Unset, |(target, _)| FieldState::Known {
                        value: Value::Text(target.into()),
                        origin: Origin::Calculated,
                    })
                }
                None => match &field.omitted {
                    Some(default) => FieldState::default_value(field.form.read(default), PACK),
                    None => FieldState::Unset,
                },
            },
        };
        observation.fields.insert(name.into(), state);
    }
    if let Some(code) = &input.code {
        let code = FieldState::explicit(Value::Text(code.clone()));
        observation.fields.insert(CODE.into(), code);
    }
    observation
}

/// The state of a field from the text that a source wrote. Text that does not
/// fit the form of the field stays as it was, as an opaque value.
///
/// tmsh writes `none` for a text field that has no value, such as
/// `description none` in `all-properties`, where REST leaves the field out. A
/// field whose default is `none` keeps the word, because REST writes it too.
fn state_of(field: &Field, text: &str) -> FieldState {
    match &field.form {
        Form::Link(_) | Form::Links(_) if matches!(text, "" | "none") => FieldState::Unset,
        Form::Text if text == "none" && field.omitted.is_none() => FieldState::Unset,
        // The sources space a monitor rule in different ways.
        Form::Monitors(_) => {
            let words: Vec<_> = text.split_whitespace().collect();
            FieldState::explicit(Value::Text(words.join(" ").into()))
        }
        Form::Text | Form::Network | Form::Link(_) | Form::Links(_) => {
            FieldState::explicit(Value::Text(text.into()))
        }
        form => match form.read(text) {
            Value::Text(text) => FieldState::Opaque(text),
            value => FieldState::explicit(value),
        },
    }
}

/// True when a value of a customer fits a field of this form.
fn fits(form: &Form, value: &Value) -> bool {
    matches!(
        (form, value),
        (
            Form::Text | Form::Network | Form::Link(_) | Form::Monitors(_),
            Value::Text(_)
        ) | (Form::Integer, Value::Integer(_))
            | (Form::Flag, Value::Flag(_))
            | (Form::Address, Value::Address(_))
            | (Form::Endpoint, Value::Endpoint(_))
            | (Form::Links(_), Value::List(_))
    )
}

/// Checks an observation of a customer against the catalogue: the kind, the
/// key and each field and its value type.
///
/// # Errors
/// `invalid` with the field path.
pub fn check(observation: &Observation) -> Result<(), Problem> {
    let schema = schema();
    let Some(known) = schema.get(&observation.key.kind) else {
        return Err(refuse(
            observation,
            format!("{} is not a catalogued kind", observation.key.kind.path()),
        ));
    };
    check_fields(observation, known, schema, "")
}

fn refuse(observation: &Observation, what: String) -> Problem {
    Problem::new(Class::Invalid, "bigip.observation.invalid", what)
        .target(observation.key.to_string())
}

fn check_fields(
    observation: &Observation,
    known: &KindSchema,
    schema: &Schema,
    path: &str,
) -> Result<(), Problem> {
    for (name, state) in &observation.fields {
        let field = known.fields.iter().find(|field| *field.name == **name);
        let fits = match (field, state.value()) {
            (Some(_), None) => true,
            (Some(field), Some(value)) => fits(&field.form, value),
            (None, value) => {
                &**name == CODE
                    && known.code.is_some()
                    && value.is_none_or(|value| matches!(value, Value::Text(_)))
            }
        };
        if !fits {
            let what = match (field, state.value()) {
                (Some(_), Some(value)) => format!("{path}{name} has the wrong type: {value}"),
                _ => format!("{path}{name} is not a field of {}", known.kind.path()),
            };
            return Err(refuse(observation, what));
        }
    }
    let part_kind = known.fields.iter().find_map(|field| match &field.form {
        Form::Parts(kind) => Some(kind),
        _ => None,
    });
    for (name, part) in &observation.parts {
        let known_part = part_kind.and_then(|kind| schema.get(kind));
        let right_key = part_kind.is_some_and(|kind| part.key.kind == *kind)
            && part.key.name.as_deref() == Some(name.as_ref());
        let Some(known_part) = known_part.filter(|_| right_key) else {
            return Err(refuse(
                observation,
                format!("the part {name} has the wrong key"),
            ));
        };
        check_fields(part, known_part, schema, &format!("{path}{name}."))?;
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

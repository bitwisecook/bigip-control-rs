// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Semantic operations on iApps LX workload blocks.

use std::collections::BTreeMap;

use bigip_call::{
    Class, Problem,
    secret::{SecretToken, is_secret_field},
};
use bigip_object::{ObjectRef, Observation, Presence, Value};
use serde::{Deserialize, Serialize};

use crate::{Change, Edit, FieldPath, Operation, Plan, Requirement, blocker};

/// The internal kind of an LX workload block observation.
pub const KIND: &str = "sys/iapps-lx-block";
/// The field carrying the safe block metadata.
pub const STATE: &str = "state";
const LIFECYCLE: &str = "lifecycle";

/// The reviewed installed template for an instance creation.
pub const REVIEW: &str = "review";
/// The versioned reference to input values for an instance creation.
pub const INPUTS: &str = "inputs";

/// Makes a synthetic key for the name reserved by a block creation.
#[must_use]
pub fn creation_key(name: &str) -> Option<ObjectRef> {
    valid_name(name).then(|| ObjectRef::new(KIND, &format!("/name/{name}")))
}

/// The proposed name of a block whose UUID will be allocated by the device.
#[must_use]
pub fn creation_name(key: &ObjectRef) -> Option<&str> {
    let name = key.name.as_deref()?.strip_prefix("/name/")?;
    (key.kind.path() == KIND && key.parent.is_none() && valid_name(name)).then_some(name)
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.trim() == name
        && !name.contains('/')
        && !name.chars().any(char::is_control)
}

/// Drafts a block creation with no input values in the plan. It also reads the
/// template, so that the preview can check it.
#[must_use]
pub fn creation(key: ObjectRef, template: &str, review: String, inputs: SecretToken) -> [Edit; 3] {
    [
        Edit::RequirePresent {
            key: ObjectRef::new(KIND, &format!("/{template}")),
        },
        Edit::Set {
            key: key.clone(),
            path: FieldPath::new([REVIEW]),
            value: Value::Text(review.into()),
        },
        Edit::Secret {
            key,
            path: FieldPath::new([INPUTS]),
            token: inputs,
            recorded: None,
        },
    ]
}

/// A block's lifecycle state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// A reusable template.
    Template,
    /// A workload instance with no binding.
    Unbound,
    /// A workload being deployed.
    Binding,
    /// A bound workload.
    Bound,
    /// A workload being deactivated.
    Unbinding,
    /// The processor failed to bind or to unbind the workload.
    Error,
    /// A state the codec cannot interpret.
    Unknown,
}

/// One step in retiring an iApps LX workload instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retirement {
    /// Request deactivation of a bound block and verify it becomes unbound.
    Deactivate,
    /// Delete an unbound block and its stored values.
    Delete,
}

impl Retirement {
    /// The corresponding workload lifecycle step.
    #[must_use]
    pub const fn lifecycle(self) -> Lifecycle {
        match self {
            Self::Deactivate => Lifecycle::Deactivate,
            Self::Delete => Lifecycle::Delete,
        }
    }

    /// The named operation for capability qualification.
    #[must_use]
    pub const fn operation(self) -> &'static str {
        self.lifecycle().operation()
    }

    /// The usual starting state of this operation.
    #[must_use]
    pub const fn before(self) -> State {
        self.lifecycle().before()
    }

    /// An edit suitable for a one-block workload transaction.
    #[must_use]
    pub fn edit(self, key: ObjectRef) -> Edit {
        self.lifecycle().edit(key)
    }
}

/// One checked transition of an existing iApps LX workload instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    /// Bind an unbound instance through its installed processor.
    Activate,
    /// Deactivate a bound instance.
    Deactivate,
    /// Delete an unbound instance.
    Delete,
}

impl Lifecycle {
    /// Parses an operation used by a host.
    #[must_use]
    pub fn parse(action: &str) -> Option<Self> {
        match action {
            "activate" => Some(Self::Activate),
            "deactivate" => Some(Self::Deactivate),
            "delete" => Some(Self::Delete),
            _ => None,
        }
    }

    /// The named operation for capability qualification.
    #[must_use]
    pub const fn operation(self) -> &'static str {
        match self {
            Self::Activate => "activate",
            Self::Deactivate => "deactivate",
            Self::Delete => "delete",
        }
    }

    /// Whether a block in this state accepts the operation. The device takes
    /// each of them after a failed bind.
    #[must_use]
    pub fn accepts(self, state: State) -> bool {
        state == self.before() || state == State::Error
    }

    /// The usual starting state of this operation.
    #[must_use]
    pub const fn before(self) -> State {
        match self {
            Self::Activate | Self::Delete => State::Unbound,
            Self::Deactivate => State::Bound,
        }
    }

    /// The ending state, or absence for deletion.
    #[must_use]
    pub const fn after(self) -> Option<State> {
        match self {
            Self::Activate => Some(State::Bound),
            Self::Deactivate => Some(State::Unbound),
            Self::Delete => None,
        }
    }

    /// An edit suitable for a one-block workload transaction.
    #[must_use]
    pub fn edit(self, key: ObjectRef) -> Edit {
        match self {
            Self::Activate | Self::Deactivate => Edit::Set {
                key,
                path: FieldPath::new([LIFECYCLE]),
                value: Value::from(self.operation()),
            },
            Self::Delete => Edit::Delete { key },
        }
    }
}

/// Drafts replacement of the inputs of an existing instance.
#[must_use]
pub fn input_update(key: ObjectRef, inputs: SecretToken) -> Edit {
    Edit::Secret {
        key,
        path: FieldPath::new([INPUTS]),
        token: inputs,
        recorded: None,
    }
}

/// A versioned replacement of the inputs of an existing block.
#[must_use]
pub fn update_inputs(operation: &Operation) -> Option<&SecretToken> {
    if valid_key(&operation.target)
        && operation.field.as_deref() == Some(INPUTS)
        && let Change::Secret(token) = &operation.change
        && token.version().is_some()
    {
        Some(token)
    } else {
        None
    }
}

/// Whether an instance is in a stable state for an input update.
#[must_use]
pub const fn can_update(state: State) -> bool {
    matches!(state, State::Bound | State::Unbound)
}

/// The block transition encoded by one semantic operation.
#[must_use]
pub fn of_operation(operation: &Operation) -> Option<Lifecycle> {
    if !valid_key(&operation.target) {
        return None;
    }
    match (operation.field.as_deref(), &operation.change) {
        (None, Change::Delete) => Some(Lifecycle::Delete),
        (Some(LIFECYCLE), Change::Set(Value::Text(value))) => {
            Lifecycle::parse(value).filter(|action| *action != Lifecycle::Delete)
        }
        _ => None,
    }
}

fn valid_key(key: &ObjectRef) -> bool {
    key.kind.path() == KIND
        && key.parent.is_none()
        && key
            .name
            .as_deref()
            .and_then(|name| name.strip_prefix('/'))
            .is_some_and(bigip_call::is_uuid)
}

/// The parts of the block metadata that a plan needs.
#[derive(Deserialize)]
struct Metadata {
    state: State,
    #[serde(default)]
    generation: Option<u64>,
    #[serde(default)]
    inputs: Option<Vec<String>>,
}

fn metadata(baseline: &Observation) -> Option<Metadata> {
    match baseline.field(STATE).value() {
        Some(Value::Text(text)) => serde_json::from_str(text).ok(),
        _ => None,
    }
}

/// The block state recorded by the source in this observation.
#[must_use]
pub fn observed_state(baseline: &Observation) -> Option<State> {
    metadata(baseline).map(|metadata| metadata.state)
}

/// The template and its generation, from the review of a creation.
fn reviewed(review: &str) -> Option<(ObjectRef, u64)> {
    #[derive(Deserialize)]
    struct Review {
        id: String,
        generation: u64,
    }
    let review: Review = serde_json::from_str(review).ok()?;
    let key = ObjectRef::new(KIND, &format!("/{}", review.id));
    valid_key(&key).then_some((key, review.generation))
}

/// Whether a creation or an input update can have a secret in its inputs, by
/// the names that the template or the block gives them. An unknown name counts.
#[must_use]
pub fn may_have_secret_inputs(
    baselines: &BTreeMap<ObjectRef, Observation>,
    operations: &[Operation],
    key: &ObjectRef,
) -> bool {
    let template = operations
        .iter()
        .find(|op| op.target == *key && op.field.as_deref() == Some(REVIEW))
        .and_then(|op| match &op.change {
            Change::Set(Value::Text(review)) => reviewed(review),
            _ => None,
        })
        .map(|(template, _)| template);
    baselines
        .get(template.as_ref().unwrap_or(key))
        .and_then(metadata)
        .and_then(|metadata| metadata.inputs)
        .is_none_or(|inputs| inputs.iter().any(|name| is_secret_field(name)))
}

/// Why a block in this state does not accept the operation, and the way out.
fn refused_state(key: &ObjectRef, operation: &str, state: Option<State>) -> Plan {
    let way = match (operation, state) {
        ("update-inputs", Some(State::Error)) => {
            "its processor failed. Deactivate the block, update its inputs, then activate it"
        }
        ("delete", Some(State::Bound)) => "deactivate the block first",
        (_, Some(State::Binding | State::Unbinding)) => {
            "its processor still works. Load again when the block is BOUND, UNBOUND or ERROR"
        }
        (_, Some(State::Template)) => "it is a template and not an instance",
        _ => "the operation does not start from this state",
    };
    let state = state.map_or("UNKNOWN".into(), |state| {
        format!("{state:?}").to_uppercase()
    });
    Plan {
        blockers: vec![blocker(
            Class::Conflict,
            "bigip.preview.state",
            format!("{operation} of an iApps LX block in the state {state}: {way}"),
            key,
        )],
        ..Plan::default()
    }
}
pub(crate) fn plan(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    key: &ObjectRef,
) -> Plan {
    let blocked = |class, code, message| Plan {
        blockers: vec![blocker(class, code, message, key)],
        ..Plan::default()
    };
    if creation_name(key).is_some() {
        return plan_creation(baselines, edits, key);
    }
    if let [Edit::Secret { path, token, .. }] = edits
        && *path == FieldPath::new([INPUTS])
    {
        return plan_input_update(baselines, key, token);
    }
    let (field, change) = match edits {
        [Edit::Delete { .. }] => (None, Change::Delete),
        [
            Edit::Set {
                path: FieldPath(path),
                value,
                ..
            },
        ] if path.len() == 1 => (Some(path[0].clone()), Change::Set(value.clone())),
        _ => {
            return blocked(
                Class::Invalid,
                "bigip.preview.path",
                "an iApps LX lifecycle transaction changes one block by itself".into(),
            );
        }
    };
    let operation = Operation {
        target: key.clone(),
        field,
        change,
        inverse: Change::Irreversible,
    };
    let Some(action) = of_operation(&operation) else {
        return blocked(
            Class::Invalid,
            "bigip.preview.path",
            "expected a typed iApps LX block lifecycle step".into(),
        );
    };
    let Some(baseline) = baselines.get(key) else {
        return Plan {
            requirements: vec![Requirement::Read(key.clone())],
            ..Plan::default()
        };
    };
    if baseline.presence == Presence::Absent && action == Lifecycle::Delete {
        return Plan::default();
    }
    let state = observed_state(baseline);
    if baseline.presence != Presence::Present || baseline.provenance.revision.is_none() {
        return blocked(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            "iApps LX lifecycle needs the instance and its current generation".into(),
        );
    }
    if state.is_some() && state == action.after() {
        return Plan::default();
    }
    if !state.is_some_and(|state| action.accepts(state)) {
        return refused_state(key, action.operation(), state);
    }
    let effect = match action {
        Lifecycle::Activate => {
            "activation can change configuration through the block processor; coverage and an inverse are incomplete"
        }
        Lifecycle::Deactivate => {
            "deactivation can remove configuration through the block processor; coverage and an inverse are incomplete"
        }
        Lifecycle::Delete => {
            "deletion removes the block and its stored inputs; an inverse is unavailable"
        }
    };
    Plan {
        operations: vec![operation],
        irreversible: vec![blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            effect.into(),
            key,
        )],
        ..Plan::default()
    }
}

/// Why the reviewed template cannot make this block: it is gone or it changed.
fn refused_template(
    baselines: &BTreeMap<ObjectRef, Observation>,
    review: &Value,
    key: &ObjectRef,
) -> Option<Problem> {
    let Value::Text(review) = review else {
        return None;
    };
    let (template, generation) = reviewed(review)?;
    let found = baselines.get(&template)?;
    if found.presence == Presence::Absent {
        return Some(blocker(
            Class::NotFound,
            "bigip.preview.absent",
            "the reviewed iApps LX template is not on the device".into(),
            key,
        ));
    }
    (metadata(found)?.generation != Some(generation)).then(|| {
        blocker(
            Class::Stale,
            "bigip.preview.changed",
            "the iApps LX template changed after its review".into(),
            key,
        )
    })
}

fn plan_creation(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    key: &ObjectRef,
) -> Plan {
    let blocked = |class, code, message: &str| Plan {
        blockers: vec![blocker(class, code, message.into(), key)],
        ..Plan::default()
    };
    let changes: Vec<&Edit> = edits.iter().filter(|edit| !edit.is_requirement()).collect();
    let [
        Edit::Set {
            key: review_key,
            path: review_path,
            value,
        },
        Edit::Secret {
            key: input_key,
            path: input_path,
            token,
            ..
        },
    ] = changes[..]
    else {
        return blocked(
            Class::Invalid,
            "bigip.preview.path",
            "an iApps LX creation needs one reviewed template and its protected inputs",
        );
    };
    if key != review_key
        || key != input_key
        || *review_path != FieldPath::new([REVIEW])
        || *input_path != FieldPath::new([INPUTS])
        || !matches!(value, Value::Text(_))
        || token.version().is_none()
    {
        return blocked(
            Class::Invalid,
            "bigip.preview.path",
            "the iApps LX creation review or input reference is invalid",
        );
    }
    let Some(baseline) = baselines.get(key) else {
        return Plan {
            requirements: vec![Requirement::Read(key.clone())],
            ..Plan::default()
        };
    };
    match baseline.presence {
        Presence::Present => {
            return blocked(
                Class::Conflict,
                "bigip.preview.exists",
                "an iApps LX block already has this name",
            );
        }
        Presence::Unknown(_) => {
            return blocked(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                "the block catalogue did not establish that the name is vacant",
            );
        }
        Presence::Absent => {}
    }
    if let Some(problem) = refused_template(baselines, value, key) {
        return Plan {
            blockers: vec![problem],
            ..Plan::default()
        };
    }
    Plan {
        operations: [(REVIEW, Change::Set(value.clone())), (INPUTS, Change::Secret(token.clone()))]
            .into_iter()
            .map(|(field, change)| Operation {
                target: key.clone(),
                field: Some(field.into()),
                change,
                inverse: Change::Irreversible,
            })
            .collect(),
        irreversible: vec![blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            "iApps LX creation stores inputs in a new block; its processor effects and inverse are incomplete".into(),
            key,
        )],
        ..Plan::default()
    }
}

fn plan_input_update(
    baselines: &BTreeMap<ObjectRef, Observation>,
    key: &ObjectRef,
    inputs: &SecretToken,
) -> Plan {
    let operation = Operation {
        target: key.clone(),
        field: Some(INPUTS.into()),
        change: Change::Secret(inputs.clone()),
        inverse: Change::Irreversible,
    };
    let blocked = |class, code, message: &str| Plan {
        blockers: vec![blocker(class, code, message.into(), key)],
        ..Plan::default()
    };
    if update_inputs(&operation).is_none() {
        return blocked(
            Class::Invalid,
            "bigip.preview.path",
            "iApps LX input update needs a block UUID and a versioned input reference",
        );
    }
    let Some(baseline) = baselines.get(key) else {
        return Plan {
            requirements: vec![Requirement::Read(key.clone())],
            ..Plan::default()
        };
    };
    if baseline.presence != Presence::Present || baseline.provenance.revision.is_none() {
        return blocked(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            "iApps LX input update needs the instance and its current generation",
        );
    }
    if !observed_state(baseline).is_some_and(can_update) {
        return refused_state(key, "update-inputs", observed_state(baseline));
    }
    Plan {
        operations: vec![operation],
        irreversible: vec![blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            "replacing iApps LX inputs can restart the workload; processor effects and an inverse are incomplete".into(),
            key,
        )],
        ..Plan::default()
    }
}

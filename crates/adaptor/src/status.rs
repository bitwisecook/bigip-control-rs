// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The state that a device reports for each object of a workload. It only
//! reads, and it is not evidence for the outcome of a run.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Call, Class, Problem};
use bigip_object::{Kind, ObjectRef, Presence, UnreadReason, Value, View};
use bigip_planner::root;

use crate::appliance::Appliance;
use crate::stats::{Facet, StatId, statistics};

const AVAILABILITY: &str = "status.availability";
const ENABLED: &str = "status.enabled";
const REASON: &str = "status.reason";

/// The state of one object, with the words of the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectStatus {
    /// The object, or the entry of an object.
    pub object: ObjectRef,
    /// The state.
    pub state: State,
    /// The availability, as the device gives it.
    pub availability: Option<Box<str>>,
    /// Whether it is enabled, as the device gives it. A disabled object can be
    /// available.
    pub enabled: Option<Box<str>>,
    /// The reason that the device gives for the availability.
    pub reason: Option<Box<str>>,
}

/// Whether an object can serve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum State {
    /// The device reports `available`.
    Available,
    /// The device reports `offline`.
    Offline,
    /// The device does not have the object.
    Absent,
    /// There is no proof of a state.
    Unknown(NoStatus),
}

/// Why the state of an object is not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NoStatus {
    /// The kind has no status, or no driver of this device can read it.
    Unsupported,
    /// The account cannot see it.
    Denied,
    /// The device gave no status that belongs to this object alone.
    NotReported,
    /// The device reports another word, such as `unknown` for an object that no
    /// monitor tests. `availability` has it.
    Other,
}

impl State {
    /// The word, such as `available`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Offline => "offline",
            Self::Absent => "absent",
            Self::Unknown(_) => "unknown",
        }
    }

    /// Why the state is not known, or `None` for a known one.
    #[must_use]
    pub fn no_status(self) -> Option<NoStatus> {
        match self {
            Self::Unknown(why) => Some(why),
            _ => None,
        }
    }
}

impl NoStatus {
    /// The word, such as `denied`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Denied => "denied",
            Self::NotReported => "not-reported",
            Self::Other => "other",
        }
    }
}

impl ObjectStatus {
    fn without(object: &ObjectRef, state: State) -> Self {
        Self {
            object: object.clone(),
            state,
            availability: None,
            enabled: None,
            reason: None,
        }
    }
}

impl Appliance {
    /// Reads the state of each object, in the given order.
    ///
    /// # Errors
    /// The problem of the driver, unless it refuses the account or has no route
    /// for the kind. Those objects are unknown.
    pub fn status(&self, call: &Call, objects: &[ObjectRef]) -> Result<Vec<ObjectStatus>, Problem> {
        let roots: BTreeSet<ObjectRef> = objects.iter().map(|key| root(key).clone()).collect();
        let (view, denied) = self.visible(call, roots.into_iter().collect())?;
        let present: BTreeSet<Kind> = objects
            .iter()
            .filter(|key| view.get(key).is_some())
            .map(|key| key.kind.clone())
            .filter(|kind| {
                statistics()
                    .get(&StatId::new(&kind.path(), AVAILABILITY))
                    .is_some()
            })
            .collect();
        let mut facets = BTreeMap::new();
        for kind in present {
            let facet = match self.statistics(call, &view, &kind) {
                Ok(facet) => Ok(facet),
                Err(problem) => Err(unread(&problem).ok_or(problem)?),
            };
            facets.insert(kind, facet);
        }
        Ok(objects
            .iter()
            .map(|key| {
                if denied.contains(root(key)) {
                    return ObjectStatus::without(key, State::Unknown(NoStatus::Denied));
                }
                if view.get(key).is_none() {
                    return ObjectStatus::without(key, not_present(&view, key));
                }
                match facets.get(&key.kind) {
                    Some(Ok(facet)) => reported(facet, key),
                    Some(Err(why)) => ObjectStatus::without(key, State::Unknown(*why)),
                    None => ObjectStatus::without(key, State::Unknown(NoStatus::Unsupported)),
                }
            })
            .collect())
    }

    /// The view of the objects that the account can see, and the others.
    fn visible(
        &self,
        call: &Call,
        mut roots: Vec<ObjectRef>,
    ) -> Result<(View, BTreeSet<ObjectRef>), Problem> {
        let denied = |problem: &Problem| problem.class == Class::Denied;
        match self.load(call, roots.as_slice()) {
            Err(problem) if denied(&problem) => {}
            read => return Ok((read?, BTreeSet::new())),
        }
        let mut hidden = BTreeSet::new();
        for key in &roots {
            match self.load(call, std::slice::from_ref(key)) {
                Err(problem) if denied(&problem) => {
                    hidden.insert(key.clone());
                }
                read => {
                    read?;
                }
            }
        }
        roots.retain(|key| !hidden.contains(key));
        Ok((self.load(call, roots.as_slice())?, hidden))
    }
}

fn unread(problem: &Problem) -> Option<NoStatus> {
    match problem.class {
        Class::Denied => Some(NoStatus::Denied),
        Class::Unsupported => Some(NoStatus::Unsupported),
        Class::NotFound => Some(NoStatus::NotReported),
        _ => None,
    }
}

fn not_present(view: &View, key: &ObjectRef) -> State {
    match view.observation(root(key)) {
        Some(owner) => match &owner.presence {
            Presence::Absent => State::Absent,
            Presence::Present if key.parent.is_some() && owner.provenance.complete => State::Absent,
            Presence::Unknown(UnreadReason::NotVisible) => State::Unknown(NoStatus::Denied),
            Presence::Unknown(UnreadReason::Unsupported) => State::Unknown(NoStatus::Unsupported),
            _ => State::Unknown(NoStatus::NotReported),
        },
        None => State::Unknown(NoStatus::NotReported),
    }
}

fn reported(facet: &Facet, key: &ObjectRef) -> ObjectStatus {
    let [sample] = facet.samples(key) else {
        return ObjectStatus::without(key, State::Unknown(NoStatus::NotReported));
    };
    let text = |name: &str| match sample.values.get(&StatId::new(&key.kind.path(), name)) {
        Some(Value::Text(text)) => Some(text.as_ref().into()),
        _ => None,
    };
    let availability: Option<Box<str>> = text(AVAILABILITY);
    ObjectStatus {
        object: key.clone(),
        state: match availability.as_deref() {
            Some("available") => State::Available,
            Some("offline") => State::Offline,
            Some(_) => State::Unknown(NoStatus::Other),
            None => State::Unknown(NoStatus::NotReported),
        },
        availability,
        enabled: text(ENABLED),
        reason: text(REASON),
    }
}

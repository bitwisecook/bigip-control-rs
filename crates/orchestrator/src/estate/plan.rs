// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use bigip_estate::{Authority, AuthorityKind};
use bigip_model::{
    lifecycle::{Change, CheckedChange, Kind, ObjectId, ObjectMutation, Observation},
    secret::{self, SecretToken},
};
use serde::{Deserialize, Serialize, Serializer, ser::SerializeStruct as _};
use serde_json::Value;

use super::allocation::Baseline;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Object {
    pub id: ObjectId,
    /// The managed fields. A field for a secret has a
    /// [token](bigip_model::secret), because a plan can be saved and reviewed.
    pub desired: Value,
    #[serde(default)]
    pub requires: BTreeSet<ObjectId>,
    #[serde(default)]
    pub borrowed: bool,
}

/// The virtual server that serves one site, and the DNS member that publishes
/// it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ServingPath {
    pub name: String,
    pub listener: ObjectId,
    pub dns_member: ObjectId,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Manifest {
    pub application: String,
    pub revision: String,
    pub authorities: BTreeMap<String, Authority>,
    pub sites: Vec<ServingPath>,
    pub publication: ObjectId,
    pub objects: Vec<Object>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PlanStep {
    pub object: Object,
    pub activation: bool,
}

#[derive(Clone, Debug, thiserror::Error, Eq, PartialEq)]
#[non_exhaustive]
pub enum PlanError {
    #[error("invalid estate plan: {0}")]
    Invalid(String),
    #[error("cyclic dependencies among {}", join(.0))]
    Cycle(Vec<ObjectId>),
}

fn join(objects: &[ObjectId]) -> String {
    let objects: Vec<_> = objects.iter().map(ToString::to_string).collect();
    objects.join(", ")
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Plan {
    pub(crate) manifest: Manifest,
    pub(crate) steps: Vec<PlanStep>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) baselines: Vec<Baseline>,
}

impl Plan {
    /// Validates the authorities, service links and publication dependencies,
    /// and puts the steps in order.
    ///
    /// # Errors
    /// Returns an error if the plan is incomplete, ambiguous or cyclic, or if it
    /// contains the value of a secret. The error does not contain that value.
    pub fn build(manifest: Manifest) -> Result<Self, PlanError> {
        if manifest.application.trim().is_empty()
            || manifest.revision.trim().is_empty()
            || manifest.sites.is_empty()
            || manifest.publication.kind != Kind::WideIp
        {
            return Err(invalid(
                "application, revision, sites and an A wide IP are required",
            ));
        }
        let mut objects = BTreeMap::new();
        for object in &manifest.objects {
            validate_object(&manifest, object)?;
            if objects.insert(object.id.clone(), object).is_some() {
                return Err(invalid(format!("duplicate object {}", object.id)));
            }
        }
        let steps = order(&objects, &BTreeSet::from([&manifest.publication]))?;
        validate_publication(&manifest, &objects)?;
        Ok(Self {
            manifest,
            steps,
            baselines: Vec::new(),
        })
    }

    #[must_use]
    pub fn application(&self) -> &str {
        &self.manifest.application
    }

    #[must_use]
    pub fn revision(&self) -> &str {
        &self.manifest.revision
    }

    #[must_use]
    pub fn steps(&self) -> &[PlanStep] {
        &self.steps
    }

    /// Returns the secrets that the agent of each authority must supply.
    ///
    /// Use this to prepare the maps and the sources of the agents. A borrowed
    /// object is not in the result, because no agent writes it.
    #[must_use]
    pub fn secrets(&self) -> BTreeMap<&str, BTreeSet<SecretToken>> {
        let mut secrets = BTreeMap::<_, BTreeSet<_>>::new();
        for PlanStep { object, .. } in &self.steps {
            let tokens = secret::tokens(&object.desired).unwrap_or_default();
            if !object.borrowed && !tokens.is_empty() {
                let of_authority = secrets.entry(object.id.authority.as_str()).or_default();
                of_authority.extend(tokens.into_iter().map(|(_, token)| token));
            }
        }
        secrets
    }

    /// Returns a summary of the changes. It never contains a configuration
    /// value.
    #[must_use]
    pub fn preview(&self, observed: &BTreeMap<ObjectId, Observation>) -> Vec<PreviewStep> {
        let mut blocked = BTreeSet::new();
        self.steps
            .iter()
            .map(|step| {
                let mut action = self.preview_step(step, observed.get(&step.object.id));
                if step.object.requires.iter().any(|id| blocked.contains(id))
                    && !matches!(action, PreviewAction::Blocked(_))
                {
                    action = PreviewAction::Blocked(BlockReason::Dependency);
                }
                if matches!(action, PreviewAction::Blocked(_)) {
                    blocked.insert(step.object.id.clone());
                }
                PreviewStep {
                    id: step.object.id.clone(),
                    requires: step.object.requires.clone(),
                    activation: step.activation,
                    action,
                }
            })
            .collect()
    }

    fn preview_step(&self, step: &PlanStep, observed: Option<&Observation>) -> PreviewAction {
        let Some(observed) = observed else {
            return PreviewAction::Blocked(BlockReason::NotObserved);
        };
        if !self.allocation_matches(step, observed) {
            return PreviewAction::Blocked(BlockReason::Allocation);
        }
        if observed.is_usable() && self.matches(step, observed) {
            return PreviewAction::AlreadySatisfied;
        }
        if *observed == Observation::Unknown {
            return PreviewAction::Blocked(BlockReason::NotObserved);
        }
        if step.object.borrowed {
            return PreviewAction::Blocked(BlockReason::Borrowed);
        }
        if !observed.is_reversible_by(&self.manifest.application) {
            return PreviewAction::Blocked(BlockReason::NotRestorable);
        }
        let change = CheckedChange {
            object: &step.object.id,
            expected: observed,
            owner: &self.manifest.application,
            change: Change::Ensure(&step.object.desired),
        };
        if change.cooperative_fence().is_err() {
            return PreviewAction::Blocked(BlockReason::NoRevision);
        }
        match change.operations().map(|operations| operations.forward) {
            Some(ObjectMutation::Create(_)) => PreviewAction::Create,
            Some(ObjectMutation::Update(_)) => PreviewAction::Update,
            _ => PreviewAction::Blocked(BlockReason::Operation),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PreviewStep {
    pub id: ObjectId,
    pub requires: BTreeSet<ObjectId>,
    pub activation: bool,
    #[serde(flatten)]
    pub action: PreviewAction,
}

/// What a deployment does to one object. In JSON, this is the two fields
/// `action` and `reason`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreviewAction {
    Create,
    Update,
    AlreadySatisfied,
    Blocked(BlockReason),
}

impl PreviewAction {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::AlreadySatisfied => "already_satisfied",
            Self::Blocked(_) => "blocked",
        }
    }

    /// Returns the reason if the object is blocked.
    #[must_use]
    pub const fn reason(self) -> Option<BlockReason> {
        match self {
            Self::Blocked(reason) => Some(reason),
            _ => None,
        }
    }
}

impl Serialize for PreviewAction {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("PreviewAction", 2)?;
        fields.serialize_field("action", self.as_str())?;
        fields.serialize_field("reason", &self.reason().map(BlockReason::as_str))?;
        fields.end()
    }
}

/// Why a deployment cannot change an object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum BlockReason {
    Allocation,
    NotObserved,
    Borrowed,
    NotRestorable,
    NoRevision,
    Operation,
    Dependency,
}

impl BlockReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allocation => "serving allocation differs from the stage baseline",
            Self::NotObserved => "observation is missing or incomplete",
            Self::Borrowed => "borrowed object differs from the required state",
            Self::NotRestorable => "baseline ownership or restoration is unverified",
            Self::NoRevision => "baseline has no revision or absence epoch for cooperative fencing",
            Self::Operation => "unresolved object operation",
            Self::Dependency => "a dependency is blocked",
        }
    }
}

impl fmt::Display for BlockReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

fn validate_object(manifest: &Manifest, object: &Object) -> Result<(), PlanError> {
    use AuthorityKind::{Dns, Firewall, Ltm, Waf};
    let authority = manifest
        .authorities
        .get(&object.id.authority)
        .ok_or_else(|| invalid(format!("unknown authority {:?}", object.id.authority)))?;
    let expected = match object.id.kind {
        Kind::DnsServerVirtual | Kind::DnsPool | Kind::WideIp => Dns,
        Kind::WafPolicy => Waf,
        Kind::FirewallPolicy => Firewall,
        _ => Ltm,
    };
    if authority.kind != expected
        || authority.writer.trim().is_empty()
        || !authority.members.contains(&authority.writer)
        || authority.members.iter().any(|id| id.trim().is_empty())
        || object.id.partition.trim().is_empty()
        || object.id.name.trim().is_empty()
        || (expected == Ltm && !object.id.is_qualified())
        || !object.desired.is_object()
    {
        return Err(invalid(format!(
            "invalid authority, identity or desired state for {}",
            object.id
        )));
    }
    secret::tokens(&object.desired).map_err(|error| invalid(format!("{}: {error}", object.id)))?;
    if (object.id.kind == Kind::WideIp && object.id != manifest.publication)
        || (matches!(expected, Waf | Firewall) && !object.borrowed)
    {
        return Err(invalid(format!("unsupported managed object {}", object.id)));
    }
    Ok(())
}

pub(super) fn order(
    objects: &BTreeMap<ObjectId, &Object>,
    activation: &BTreeSet<&ObjectId>,
) -> Result<Vec<PlanStep>, PlanError> {
    let mut pending = BTreeMap::new();
    let mut consumers = BTreeMap::<_, Vec<_>>::new();
    for (id, object) in objects {
        pending.insert(id, object.requires.len());
        for dependency in &object.requires {
            if !objects.contains_key(dependency) {
                return Err(invalid(format!("{id} depends on missing {dependency}")));
            }
            consumers.entry(dependency).or_default().push(id);
        }
    }
    let mut ready: BTreeSet<_> = pending
        .iter()
        .filter_map(|(&id, &count)| (count == 0).then_some((activation.contains(id), id)))
        .collect();
    let mut steps = Vec::new();
    while let Some((activate, id)) = ready.pop_first() {
        pending.remove(id);
        steps.push(PlanStep {
            object: objects[id].clone(),
            activation: activate,
        });
        for consumer in consumers.get(id).into_iter().flatten() {
            if let Some(count) = pending.get_mut(*consumer) {
                *count -= 1;
                if *count == 0 {
                    ready.insert((activation.contains(consumer), consumer));
                }
            }
        }
    }
    if pending.is_empty() {
        Ok(steps)
    } else {
        Err(PlanError::Cycle(pending.into_keys().cloned().collect()))
    }
}

fn validate_publication(
    manifest: &Manifest,
    objects: &BTreeMap<ObjectId, &Object>,
) -> Result<(), PlanError> {
    let Some(wide_ip) = objects.get(&manifest.publication) else {
        return Err(invalid("publication is missing"));
    };
    if wide_ip.borrowed || wide_ip.desired["record_type"] != "A" || wide_ip.requires.is_empty() {
        return Err(invalid(
            "publication must be a managed A wide IP with DNS pools",
        ));
    }
    let mut linked_members = BTreeSet::new();
    for pool in &wide_ip.requires {
        if pool.kind != Kind::DnsPool || pool.authority != manifest.publication.authority {
            return Err(invalid(
                "Wide IP dependencies must be pools on its DNS authority",
            ));
        }
        let mut has_member = false;
        for member in &objects[pool].requires {
            if member.kind == Kind::DnsServerVirtual {
                if member.authority != pool.authority {
                    return Err(invalid("DNS pool member must be on the pool's authority"));
                }
                linked_members.insert(member.clone());
                has_member = true;
            }
        }
        if !has_member {
            return Err(invalid(
                "every published DNS pool requires at least one member",
            ));
        }
    }
    let mut names = BTreeSet::new();
    let mut listeners = BTreeSet::new();
    for site in &manifest.sites {
        if site.name.trim().is_empty()
            || !names.insert(&site.name)
            || !listeners.insert(&site.listener)
            || site.listener.kind != Kind::Virtual
            || !objects.contains_key(&site.listener)
            || !linked_members.remove(&site.dns_member)
            || !objects[&site.dns_member].requires.contains(&site.listener)
        {
            return Err(invalid(format!(
                "missing or ambiguous serving path for site {:?}",
                site.name
            )));
        }
        if !objects[&site.listener]
            .requires
            .iter()
            .any(|pool| pool.kind == Kind::Pool && pool.authority == site.listener.authority)
        {
            return Err(invalid(format!(
                "missing backend pool for site {:?}",
                site.name
            )));
        }
    }
    if !linked_members.is_empty() {
        return Err(invalid(
            "every advertised DNS member must identify a site listener",
        ));
    }
    let mut reachable = BTreeSet::new();
    let mut todo = vec![&manifest.publication];
    while let Some(id) = todo.pop() {
        if reachable.insert(id) {
            todo.extend(&objects[id].requires);
        }
    }
    if reachable.len() != objects.len() {
        return Err(invalid(
            "all objects must be dependencies of DNS publication",
        ));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> PlanError {
    PlanError::Invalid(message.into())
}

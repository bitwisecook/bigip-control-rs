// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One device: its sources, its routes for writes and its capability records.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use bigip_call::{Call, Class, Problem};
use bigip_object::{ObjectRef, Observation};
use bigip_planner::{Edit, plan};

use crate::access::Access;
use crate::port::{ChangeSet, Transactions, Unit};
use crate::{Bound, Preview, Read, Source, View, load};

/// Evidence that a route can carry an operation on a build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capability {
    /// The kind, such as `ltm/pool`.
    pub kind: String,
    /// The operation, such as `set-member-field`.
    pub operation: String,
    /// The route.
    pub route: String,
    /// The version of the device.
    pub version: String,
    /// The build, where the evidence holds only for one build.
    pub build: Option<String>,
}

/// The capability records of the routes of the adaptor, from the capability
/// part of the catalogue. A lab run adds evidence, and a review accepts it.
#[must_use]
pub fn capabilities() -> Vec<Capability> {
    crate::catalogue()
        .capabilities()
        .into_iter()
        .filter_map(|record| {
            Some(Capability {
                kind: record.kind.into(),
                operation: record.operation.into(),
                route: record.route?.into(),
                version: record.version.into(),
                build: record.build.map(Into::into),
            })
        })
        .collect()
}

/// A route for writes: the codec, and the source that proves the identity.
#[derive(Clone)]
pub struct Writes {
    /// The transactions of the codec.
    pub transactions: Arc<dyn Transactions>,
    /// The source of the same codec, for fresh reads and the identity.
    pub source: Arc<dyn Source>,
}

impl std::fmt::Debug for Writes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Writes")
    }
}

/// Reads the access of the account of a session, one time.
pub type AccessReader = Arc<dyn Fn(&Call) -> Result<Access, Problem> + Send + Sync>;

/// One device.
#[derive(Clone)]
pub struct Appliance {
    authority: String,
    reads: Bound,
    writes: Option<Writes>,
    capabilities: Vec<Capability>,
    access: Arc<OnceLock<Access>>,
    reader: Option<AccessReader>,
}

impl std::fmt::Debug for Appliance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Appliance")
            .field("authority", &self.authority)
            .finish_non_exhaustive()
    }
}

impl Appliance {
    /// A device with a source for reads, and optionally a route for writes.
    #[must_use]
    pub fn new(authority: &str, reads: Bound, writes: Option<Writes>) -> Self {
        Self {
            authority: authority.into(),
            reads,
            writes,
            capabilities: capabilities(),
            access: Arc::new(OnceLock::new()),
            reader: None,
        }
    }

    /// The same appliance, for a session with this access. `qualify` then
    /// refuses an operation that the roles of the account do not permit.
    #[must_use]
    pub fn with_access(&self, access: Access) -> Self {
        Self {
            access: Arc::new(OnceLock::from(access)),
            ..self.clone()
        }
    }

    /// The same appliance, with a reader of the access of the account. The
    /// first `qualify` reads it, and the appliance keeps it.
    #[must_use]
    pub fn with_access_reader(&self, reader: AccessReader) -> Self {
        Self {
            access: Arc::new(OnceLock::new()),
            reader: Some(reader),
            ..self.clone()
        }
    }

    /// The access of the session, when it was read.
    #[must_use]
    pub fn access(&self) -> Option<&Access> {
        self.access.get()
    }

    /// The access of the session: read one time through the reader, if the
    /// appliance has one.
    ///
    /// # Errors
    /// The problem of the reader.
    pub fn session_access(&self, call: &Call) -> Result<Option<&Access>, Problem> {
        if let Some(access) = self.access.get() {
            return Ok(Some(access));
        }
        let Some(reader) = &self.reader else {
            return Ok(None);
        };
        let access = reader(call)?;
        Ok(Some(self.access.get_or_init(|| access)))
    }

    /// The authority.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The same appliance, with reads from another source. Writes keep their
    /// route.
    #[must_use]
    pub fn with_reads(&self, reads: Bound) -> Self {
        Self {
            reads,
            ..self.clone()
        }
    }

    /// The route of writes, if the device has one.
    #[must_use]
    pub fn writes(&self) -> Option<&Writes> {
        self.writes.as_ref()
    }

    /// Loads a read into an immutable view.
    ///
    /// # Errors
    /// As [`crate::load`].
    pub fn load(&self, call: &Call, read: impl Into<Read>) -> Result<View, Problem> {
        load(call, &self.authority, &self.reads, &read.into())
    }

    /// The pure preview of edits against the baselines in a view. No I/O.
    #[must_use]
    pub fn preview(&self, baseline: &View, edits: &[Edit]) -> Preview {
        preview(
            baseline.observations(),
            edits,
            self.writes.as_ref().map(|w| w.transactions.as_ref()),
        )
    }

    /// Reads the footprint again through the route of the write, and checks
    /// the capability, the baseline and the route. No effect.
    ///
    /// # Errors
    /// `denied` when the roles of the account do not permit an operation,
    /// `unsupported` without a capability record, `stale` when a baseline
    /// changed, with the new preview in the result of [`Self::refresh`].
    pub fn qualify(
        &self,
        call: &Call,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<Preview, Problem> {
        let writes = self.writes.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.qualify.read-only",
                "this device has no route for writes",
            )
            .operation("adaptor.qualify")
        })?;
        if !preview.is_ready() {
            return Err(preview.blockers.first().cloned().unwrap_or_else(|| {
                Problem::new(
                    Class::Invalid,
                    "bigip.preview.requirements",
                    "the preview needs inputs that tx.load() reads",
                )
            }));
        }
        if let Some(pending) = preview
            .differences
            .iter()
            .find(|d| d.classification == bigip_planner::Classification::Pending)
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.pending",
                format!(
                    "{} {} is known only after apply: give the value, then qualify again",
                    pending.key, pending.path
                ),
            )
            .operation("adaptor.qualify"));
        }
        // A secret goes only through a route that protects it: refused here,
        // before any send.
        let secret = |unit: &Unit| {
            unit.operations
                .iter()
                .any(|op| matches!(op.change, bigip_planner::Change::Secret(_)))
        };
        for unit in preview.units_for_execution().iter().filter(|u| secret(u)) {
            writes
                .transactions
                .carries_secrets_for(unit)
                .map_err(|problem| problem.operation("adaptor.qualify"))?;
        }
        // A line break only in a field whose form keeps it.
        for unit in preview.units_for_execution() {
            for op in &unit.operations {
                crate::content::content()
                    .check_operation(op)
                    .map_err(|problem| problem.operation("adaptor.qualify"))?;
            }
        }
        // A merge stages only new names.
        for unit in preview.units_for_execution() {
            crate::codec::tmsh::check_merge(unit)
                .map_err(|problem| problem.operation("adaptor.qualify"))?;
        }
        // The roles of the account, before any read of the device.
        if let Some(access) = self.session_access(call)? {
            for unit in preview.units_for_execution() {
                access.grants.check_unit(unit)?;
            }
        }
        let identity = writes.source.identity(call)?;
        for unit in preview.units_for_execution() {
            for need in &unit.needs {
                let known = self.capabilities.iter().any(|c| {
                    c.route == need.route
                        && c.operation == need.operation
                        && c.version == identity.version
                        && c.build.as_ref().is_none_or(|b| *b == identity.build)
                        && c.kind == need.kind
                });
                if !known {
                    return Err(Problem::new(
                        Class::Unsupported,
                        "bigip.qualify.capability",
                        format!(
                            "no capability record for {} of {} through {} on {} {}",
                            need.operation, need.kind, need.route, identity.version, identity.build
                        ),
                    )
                    .operation("adaptor.qualify"));
                }
            }
        }
        let fresh = self.read_again(call, preview, edits)?;
        if unfenced(fresh.units_for_execution()) != unfenced(preview.units_for_execution())
            || !fresh.is_ready()
        {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the baseline changed after the preview",
            )
            .operation("adaptor.qualify"));
        }
        let mut fresh = fresh;
        if let Some(access) = self.session_access(call)? {
            self.role_fences(call, access, &mut fresh.raw)?;
        }
        Ok(fresh)
    }

    /// The form of each fence by the role of the session. A role that makes
    /// data groups keeps a data group for each fence. A role that only adds
    /// records adds one to the data group that the provider made in the
    /// partition, and a record that exists makes the transaction fail as a
    /// data group does. A role that does neither has no fence, so the unit
    /// promises only `PerStep`.
    ///
    /// # Errors
    /// `not-found`, code `bigip.fence.no-group`, when a fence needs the data
    /// group of the provider and the partition does not have it.
    fn role_fences(&self, call: &Call, access: &Access, units: &mut [Unit]) -> Result<(), Problem> {
        const GROUP: &str = "ltm/data-group/internal";
        const RECORDS: &str = "ltm/data-group/internal/records";
        let transactions = self.writes.as_ref().map(|w| Arc::clone(&w.transactions));
        for unit in units {
            let partition = unit.partition().to_owned();
            // A narrower route where the role does not permit each write of
            // the unit.
            let permits = |kind: &str, operation: &str, field: Option<&str>| {
                access
                    .grants
                    .check(kind, operation, field, &partition)
                    .is_ok()
            };
            if let Some(narrow) = transactions.as_ref().and_then(|t| t.narrow(unit, &permits)) {
                *unit = narrow;
            }
            if unit.guarantee != crate::port::Guarantee::AtomicFenced || unit.fence.is_empty() {
                continue;
            }
            if access
                .grants
                .check(GROUP, "create", None, &partition)
                .is_ok()
            {
                continue;
            }
            if access
                .grants
                .check(RECORDS, "add-part", None, &partition)
                .is_err()
            {
                unit.fence.clear();
                unit.guarantee = crate::port::Guarantee::PerStep;
                continue;
            }
            let group =
                ObjectRef::new(GROUP, &format!("/{partition}/{}", crate::port::FENCE_GROUP));
            let present = self
                .load(call, std::slice::from_ref(&group))?
                .observation(&group)
                .is_some_and(|o| o.presence == bigip_object::Presence::Present);
            if !present {
                return Err(Problem::new(
                    Class::NotFound,
                    "bigip.fence.no-group",
                    format!(
                        "the role cannot make a fence: the provider makes the data group {group} first"
                    ),
                )
                .operation("adaptor.qualify"));
            }
            unit.fence = format!("{}/{}", crate::port::FENCE_GROUP, unit.fence);
        }
        Ok(())
    }

    /// A new preview from a fresh read through the route of the write, with
    /// the fence of each unit by the role of the session.
    ///
    /// # Errors
    /// The problem of the source, and as `qualify` for a fence that needs
    /// the data group of the provider.
    pub fn refresh(
        &self,
        call: &Call,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<Preview, Problem> {
        let mut fresh = self.read_again(call, preview, edits)?;
        if let Some(access) = self.session_access(call)? {
            self.role_fences(call, access, &mut fresh.raw)?;
        }
        Ok(fresh)
    }

    /// A new preview from a fresh read through the route of the write, with
    /// the fence that a role that makes data groups has.
    fn read_again(
        &self,
        call: &Call,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<Preview, Problem> {
        let writes = self.writes.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.qualify.read-only",
                "no route for writes",
            )
        })?;
        // The keys of the units, and of the edits: a staged copy has a key
        // of its own, and the edits still name the source.
        let mut keys: Vec<ObjectRef> = preview
            .units_for_execution()
            .iter()
            .flat_map(|u| u.each().map(|one| one.key.clone()))
            .chain(preview.differences.iter().map(|d| d.key.clone()))
            .chain(edits.iter().map(|edit| edit.key().clone()))
            .collect();
        keys.sort();
        keys.dedup();
        let fresh = load(
            call,
            &self.authority,
            &Bound::Codec(Arc::clone(&writes.source)),
            &Read::keys(keys),
        )?;
        let observations = fresh.observations();
        let mut preview = preview_with(observations, edits, writes.transactions.as_ref());
        // Each fence from the facts of its scope and the epoch of its key, so
        // that every driver with the same baseline makes the same fence.
        let mut seen: Vec<ObjectRef> = Vec::new();
        for unit in &mut preview.raw {
            let position = seen.iter().filter(|k| **k == unit.key).count();
            seen.push(unit.key.clone());
            if unit.guarantee != crate::port::Guarantee::AtomicFenced || unit.fence.is_empty() {
                continue;
            }
            if let Some(epoch) = writes
                .transactions
                .fence_epoch(call, &unit.key)
                .map_err(|problem| problem.operation("adaptor.qualify"))?
            {
                let baseline = observations
                    .get(&unit.key)
                    .filter(|o| o.presence == bigip_object::Presence::Present);
                unit.fence = crate::port::scope_fence_at(&unit.key, baseline, epoch, position);
            }
        }
        Ok(preview)
    }
}

/// The units without the names of their fences: the pure preview cannot
/// read the epoch of a fence, so the names do not count when `qualify`
/// compares it with a fresh read.
fn unfenced(units: &[Unit]) -> Vec<Unit> {
    units
        .iter()
        .cloned()
        .map(|mut unit| {
            unit.fence.clear();
            unit
        })
        .collect()
}

/// The pure preview: the planner, then the units of the codec.
#[must_use]
pub fn preview(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    codec: Option<&dyn Transactions>,
) -> Preview {
    if let Some(codec) = codec {
        preview_with(baselines, edits, codec)
    } else {
        let mut plan = plan(baselines, edits);
        let activations = activations(edits, &mut plan);
        let units = crate::codec::rest::units(&change(baselines, &plan)).unwrap_or_default();
        let units = crate::cycle::arrange_with(baselines, units, false, &activations)
            .unwrap_or_else(|problem| {
                plan.blockers.push(problem);
                vec![]
            });
        in_place(Preview::new(plan, units), baselines, &activations)
    }
}

fn preview_with(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    codec: &dyn Transactions,
) -> Preview {
    let mut plan = plan(baselines, edits);
    let activations = activations(edits, &mut plan);
    let units = codec.arrange(baselines, &change(baselines, &plan), &activations);
    let units: Vec<Unit> = match units {
        Ok(units) => units,
        Err(problem) => {
            plan.blockers.push(problem);
            vec![]
        }
    };
    let groups = groups(&units, codec);
    let mut preview = in_place(Preview::new(plan, units), baselines, &activations);
    preview.groups = groups;
    preview
}

/// The groups of an ordered plan: the units that the switch would join, by
/// their driver, in order. Empty when one driver carries them. A unit of the
/// shell (`ZoneRunner`) or of the GUI is never in a native transaction, so it
/// is a group of its own.
fn groups(units: &[Unit], codec: &dyn Transactions) -> Vec<crate::preview::Group> {
    let mut out: Vec<crate::preview::Group> = Vec::new();
    let mut last_shell = false;
    for unit in units.iter().filter(|u| crate::port::in_switch(u)) {
        let Some(driver) = codec.driver_name(unit) else {
            return Vec::new();
        };
        let shell = unit.family().alone();
        let keys = unit.each().map(|one| one.key.clone());
        match out.last_mut() {
            Some(group) if group.driver == driver && !shell && !last_shell => {
                group.keys.extend(keys);
            }
            _ => out.push(crate::preview::Group {
                driver,
                keys: keys.collect(),
            }),
        }
        last_shell = shell;
    }
    if out.len() > 1 { out } else { Vec::new() }
}

/// The activation that the program set for each owner. An owner of a kind
/// without a choice is a blocker.
fn activations(
    edits: &[Edit],
    plan: &mut bigip_planner::Plan,
) -> BTreeMap<ObjectRef, bigip_planner::Activation> {
    let mut out = BTreeMap::new();
    for edit in edits {
        let Edit::Activation { key, mode } = edit else {
            continue;
        };
        let choice = crate::cycle::cycle_of(&key.kind).filter(|cycle| {
            cycle.owner == key.kind
                && matches!(
                    cycle.apply,
                    crate::cycle::Apply::Task | crate::cycle::Apply::Increment
                )
        });
        if choice.is_none() {
            plan.blockers.push(
                Problem::new(
                    Class::Invalid,
                    "bigip.activation.kind",
                    format!(
                        "{key} has no choice of activation: only a WAF policy and an access profile can go into effect by a copy or in place"
                    ),
                )
                .target(key.to_string()),
            );
            continue;
        }
        out.insert(key.clone(), *mode);
    }
    out
}

/// Adds each owner that traffic uses and whose change goes into effect in
/// place: traffic sees the change when its apply ends, before the switch.
fn in_place(
    mut preview: Preview,
    baselines: &BTreeMap<ObjectRef, Observation>,
    activations: &BTreeMap<ObjectRef, bigip_planner::Activation>,
) -> Preview {
    for (owner, mode) in activations {
        if *mode != bigip_planner::Activation::InPlace {
            continue;
        }
        let name = owner.name.as_deref().unwrap_or_default();
        let used = baselines.get(owner).is_some_and(crate::copy::attached)
            || !crate::copy::access::access_users(baselines, name).is_empty();
        let changed = preview.raw.iter().any(|unit| {
            unit.each().any(|one| {
                one.key == *owner
                    || one.operations.iter().any(|op| op.owner() == owner)
                    || one
                        .needs
                        .iter()
                        .any(|need| need.operation == "apply" && need.kind == owner.kind.path())
            })
        });
        if used && changed {
            preview.add_in_place(owner);
        }
    }
    preview
}

fn change(baselines: &BTreeMap<ObjectRef, Observation>, plan: &bigip_planner::Plan) -> ChangeSet {
    let keys: Vec<&ObjectRef> = plan
        .operations
        .iter()
        .map(bigip_planner::Operation::owner)
        .collect();
    ChangeSet {
        baselines: baselines
            .values()
            .filter(|o| keys.contains(&&o.key))
            .cloned()
            .collect(),
        operations: plan.operations.clone(),
    }
}

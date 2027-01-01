// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Dispatch DNS changes through the same bounded estate attempt protocol.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Call, Class, Error, Problem};
use bigip_estate::{definitions::Digest, inventory::Time};

use super::{Change, Grant, Key, Proposal, PublicationError, Readback, qualify};
use crate::estate::{
    consistency::Facet,
    graph::{self, Declaration, Footprint, Graph, Target, Unsupported},
    history::{Attempt, Event, Outcome, Work},
    session::{Executor, Qualification},
};

/// The publication contract exports the authoritative `RRset` evidence, when
/// configured as an output on the exact publication declaration.
pub const AUTHORITATIVE_RRSET: &str = "authoritative-rrset";

/// Verified route binding and authoritative before-image from the provider.
#[derive(Debug)]
pub struct Current {
    pub authority: String,
    pub generation: u64,
    pub epoch: u64,
    pub now: Time,
    pub facts: BTreeSet<Digest>,
    pub records: Readback,
}

/// Submission or inspection of the same original conditional effect.
#[derive(Debug)]
pub struct Operation<'a> {
    pub change: &'a Change,
    pub attempt: &'a Attempt,
    pub material: Digest,
    pub pending_task: Option<Digest>,
}

/// An attributed result from a provider. `Applied` requires original operation
/// correlation. A matching authoritative read alone cannot establish that.
#[derive(Debug)]
pub struct Receipt {
    pub attempt: Digest,
    pub route: Digest,
    pub material: Digest,
    pub proof: Digest,
    pub task: Option<Digest>,
    pub status: Status,
}

#[derive(Debug)]
pub enum Status {
    Pending,
    Unknown,
    Refused,
    Applied { actual: Box<Readback>, now: Time },
}

/// A conditional DNS provider with authenticated apply and inspection routes.
/// The backend owns on-wire guarantees, including identity correlation and
/// exact prerequisites enforced by the authoritative server.
pub trait Provider {
    /// Read the exact current route and `RRset` before the SDK submits.
    ///
    /// # Errors
    /// The binding does not prove complete, current authority evidence.
    fn current(&mut self, call: &Call, key: &Key) -> Result<Current, Error>;

    /// Conditionally apply the original approved effect once.
    ///
    /// # Errors
    /// A possibly sent change is unresolved or the provider refused the call.
    fn apply(&mut self, call: &Call, operation: &Operation<'_>) -> Result<Receipt, Error>;

    /// Inspect the original effect and task without resubmitting.
    ///
    /// # Errors
    /// The original operation is unavailable or cannot be attributed yet.
    fn inspect(&mut self, call: &Call, operation: &Operation<'_>) -> Result<Receipt, Error>;
}

/// The reviewed route, source ownership and exact DNS change for one unit.
#[derive(Debug)]
pub struct Review {
    change: Change,
    grant: Grant,
    footprint: Footprint,
}

impl Review {
    /// Freeze the exact change and its claim on the authoritative `RRset`.
    /// Admission still requires a grant and fresh authoritative before-image.
    ///
    /// # Errors
    /// The route or owner differs from the grant or encoding is invalid.
    pub fn new(change: Change, grant: Grant) -> Result<Self, PublicationError> {
        if grant.route != change.route
            || grant.owner != change.owner
            || !grant.keys.contains(&change.key)
        {
            return Err(PublicationError::Scope);
        }
        let material = change.identity()?;
        let conflict = Digest::of("estate.dns-rrset-scope", &change.key)
            .map_err(|_| PublicationError::Encoding)?;
        let footprint = Footprint {
            representation: "dns/conditional-rrset@1".into(),
            material,
            changes: BTreeSet::new(),
            references: BTreeSet::new(),
            tenants: BTreeSet::new(),
            conflicts: [format!("dns-rrset:{conflict}")].into(),
            required_facets: [(Facet::Publication, AUTHORITATIVE_RRSET.into())].into(),
        };
        Ok(Self {
            change,
            grant,
            footprint,
        })
    }

    /// Return the footprint for the exact external route and scope epoch.
    ///
    /// # Errors
    /// Wrong unit class, owner or provider binding.
    pub fn footprint(&self, declaration: &Declaration) -> Result<Footprint, Unsupported> {
        if declaration.owner != self.grant.principal
            || declaration.class != graph::Class::Publication
            || !matches!(&declaration.target, Target::Provider { epoch, binding, .. }
                if *epoch == self.change.scope_epoch && *binding == self.change.route)
        {
            return Err(Unsupported {
                capability: "the exact authorised DNS publication route".into(),
            });
        }
        Ok(self.footprint.clone())
    }
}

/// A worker for one exact DNS effect. Reopening it requires the original
/// review and provider route. The session owns the durable attempt.
#[derive(Debug)]
pub struct DnsExecutor<P> {
    provider: P,
    review: Review,
    effect: Digest,
    authority: String,
    generation: u64,
    epoch: u64,
    emits_rrset: bool,
}

impl<P> DnsExecutor<P> {
    /// Bind the worker to one immutable unit of the admitted graph.
    ///
    /// # Errors
    /// The material, outputs, scope or owner differs from the graph.
    pub fn open(provider: P, graph: &Graph, unit: &str, review: Review) -> Result<Self, Problem> {
        let selected = graph
            .units()
            .get(unit)
            .filter(|selected| {
                selected.class == graph::Class::Publication
                    && selected.footprint == review.footprint
                    && selected.binding == Some(review.change.route)
                    && selected.key.owner == review.grant.principal
                    && selected.key.writer_epoch == review.change.scope_epoch
                    && selected
                        .outputs
                        .keys()
                        .all(|name| name == AUTHORITATIVE_RRSET)
            })
            .ok_or_else(scope_problem)?;
        let effect = Digest::of(
            "estate.operation-effect",
            &(graph.digest(), unit, &selected.footprint),
        )
        .map_err(|_| scope_problem())?;
        Ok(Self {
            provider,
            review,
            effect,
            authority: selected.key.authority.clone(),
            generation: selected.key.generation,
            epoch: selected.key.writer_epoch,
            emits_rrset: selected.outputs.contains_key(AUTHORITATIVE_RRSET),
        })
    }

    fn check(&self, work: &Work) -> Result<(), Problem> {
        if work.class == graph::Class::Publication
            && work.exact_effect == self.effect
            && work.authority == self.authority
            && work.target_generation == self.generation
            && work.writer_epoch == self.epoch
        {
            Ok(())
        } else {
            Err(scope_problem())
        }
    }
}

impl<P: Provider> Executor for DnsExecutor<P> {
    fn qualify(&mut self, call: &Call, work: &Work) -> Result<Qualification, Error> {
        self.check(work)?;
        let current = self.provider.current(call, &self.review.change.key)?;
        if current.authority != self.authority
            || current.generation != self.generation
            || current.epoch != self.epoch
        {
            return Err(scope_problem().into());
        }
        let Proposal::Change(qualified) = qualify(
            &self.review.grant.principal,
            &self.review.grant,
            &current.records,
            self.review.change.delta.clone(),
            current.now,
        )
        .map_err(|error| publication_problem(&error))?
        else {
            return Err(publication_problem(&PublicationError::Conflict).into());
        };
        if *qualified != self.review.change {
            return Err(publication_problem(&PublicationError::Conflict).into());
        }
        let evidence = Digest::of(
            "estate.dns-dispatch-evidence",
            &(self.effect, qualified.baseline, current.now, &current.facts),
        )
        .map_err(|_| scope_problem())?;
        Ok(Qualification {
            exact_effect: self.effect,
            target_generation: current.generation,
            writer_epoch: current.epoch,
            evidence,
            facts: current.facts,
        })
    }

    fn submit(&mut self, call: &Call, work: &Work, attempt: &Attempt) -> Result<Event, Error> {
        self.check(work)?;
        let operation = Operation {
            change: &self.review.change,
            attempt,
            material: self.review.footprint.material,
            pending_task: None,
        };
        let receipt = self.provider.apply(call, &operation)?;
        intake(&operation, receipt, self.effect, self.emits_rrset)
    }

    fn inspect(
        &mut self,
        call: &Call,
        work: &Work,
        attempt: &Attempt,
        task: Option<Digest>,
    ) -> Result<Event, Error> {
        self.check(work)?;
        let operation = Operation {
            change: &self.review.change,
            attempt,
            material: self.review.footprint.material,
            pending_task: task,
        };
        let receipt = self.provider.inspect(call, &operation)?;
        intake(&operation, receipt, self.effect, self.emits_rrset)
    }
}

fn intake(
    operation: &Operation<'_>,
    receipt: Receipt,
    effect: Digest,
    emits_rrset: bool,
) -> Result<Event, Error> {
    if receipt.attempt != operation.attempt.id
        || receipt.route != operation.change.route
        || receipt.material != operation.material
        || operation
            .pending_task
            .is_some_and(|task| receipt.task != Some(task))
    {
        return Err(scope_problem().into());
    }
    let mut outputs = BTreeMap::new();
    let (outcome, task, proof) = match receipt.status {
        Status::Pending => {
            let task = receipt.task.ok_or_else(scope_problem)?;
            (Outcome::Accepted, Some(task), receipt.proof)
        }
        Status::Unknown => (Outcome::InDoubt, operation.pending_task, receipt.proof),
        Status::Refused => (Outcome::Refused, None, receipt.proof),
        Status::Applied { actual, now } => {
            let observed = operation
                .change
                .verify(&actual, now)
                .map_err(|error| publication_problem(&error))?;
            if emits_rrset {
                outputs.insert(AUTHORITATIVE_RRSET.into(), observed);
            }
            let evidence = Digest::of("estate.dns-effect-evidence", &(receipt.proof, observed))
                .map_err(|_| scope_problem())?;
            (Outcome::Verified, receipt.task, evidence)
        }
    };
    let id = Digest::of(
        "estate.dns-event",
        &(receipt.attempt, effect, outcome, task, proof, &outputs),
    )
    .map_err(|_| scope_problem())?;
    Ok(Event {
        id,
        attempt: receipt.attempt,
        scope: effect,
        outcome,
        task,
        evidence: proof,
        outputs,
    })
}

fn scope_problem() -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.preview.requirements",
        "the DNS effect or result differs from the exact reviewed route",
    )
}

fn publication_problem(error: &PublicationError) -> Problem {
    Problem::new(Class::Stale, "bigip.preview.changed", error.to_string())
}

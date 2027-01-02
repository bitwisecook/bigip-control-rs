// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Authorised SDK access to the bounded estate driver.

use std::collections::BTreeSet;

use bigip_call::Call;
use bigip_estate::{definitions::Digest, inventory::Time};
use thiserror::Error;

use super::{
    consistency::{Contract, Cut, Reading},
    decision::{self, Action, Blocker, BoundValues, Candidate, Decision, Limits},
    graph::Graph,
    history::{
        Accept, Admission, Attempt, Claim, Command, Committed, ConditionalStore, Event, History,
        HistoryError, Progress, QualifiedAttempt, Release, RunView, SettlementRequest, Work,
        WorkRecord, routes::Route, shared::Need,
    },
};

mod routed;

pub use super::history::DriverMode;
pub use routed::RoutedExecutor;

/// The exact scope the session asks its host to authorise on every call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Accept(Digest),
    Read(Digest),
    Advance(Digest),
    Admit {
        run: Digest,
        candidate: Digest,
        approval: Digest,
        expires: u64,
    },
    Dispatch {
        run: Digest,
        operation: Digest,
    },
    Inspect {
        run: Digest,
        operation: Digest,
    },
}

/// A host's current principal and grants. Authority is checked on replay too.
pub trait Authorizer {
    fn allows(&self, principal: &str, scope: Access) -> bool;

    /// Current authority time in Unix seconds for lease and evidence checks.
    fn now(&self) -> u64;
}

/// Fresh, independently checked native or provider dispatch evidence. The
/// qualified backend keeps the same target and route until submission.
#[derive(Clone, Debug)]
pub struct Qualification {
    pub exact_effect: Digest,
    pub target_generation: u64,
    pub writer_epoch: u64,
    pub evidence: Digest,
    pub facts: BTreeSet<Digest>,
}

/// A trusted executor. Qualification and inspection are read operations. One
/// call to `submit` may send only the correlated, authorised native effect.
pub trait Executor {
    /// Check the exact current target, authority, before-image and rights.
    ///
    /// # Errors
    /// The effect cannot be qualified on this connection or binding.
    fn qualify(&mut self, call: &Call, work: &Work) -> Result<Qualification, bigip_call::Error>;

    /// Send once using the already qualified route.
    ///
    /// # Errors
    /// The effect outcome is unresolved. The original attempt stays durable.
    fn submit(
        &mut self,
        call: &Call,
        work: &Work,
        attempt: &Attempt,
    ) -> Result<Event, bigip_call::Error>;

    /// Inspect the exact original attempt and task, without submitting again.
    ///
    /// # Errors
    /// The effect cannot currently be attributed or read.
    fn inspect(
        &mut self,
        call: &Call,
        work: &Work,
        attempt: &Attempt,
        task: Option<Digest>,
    ) -> Result<Event, bigip_call::Error>;

    /// Collect the independent final readings from the authorised sources in
    /// the contract. The SDK performs the comparison and conditional settlement.
    /// A runtime without a configured reader can leave settlement to the host.
    ///
    /// # Errors
    /// A read was denied, interrupted, or cannot establish the comparison cut.
    fn comparison(
        &mut self,
        _call: &Call,
        _run: Digest,
        _contract: &Contract,
    ) -> Result<Option<Comparison>, bigip_call::Error> {
        Ok(None)
    }
}

/// Scoped observations for the final CARS cut. A receipt that merely reports
/// a successful write cannot substitute for these independent readings.
#[derive(Debug)]
pub struct Comparison {
    pub cut: Cut,
    pub readings: Vec<Reading>,
}

/// A caller's expected checkpoint in one authorised run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cursor {
    pub run: Digest,
    pub version: u64,
}

/// A page of scoped work from one immutable checkpoint.
#[derive(Clone, Debug)]
pub struct Explanation {
    pub entries: Vec<(Digest, WorkRecord)>,
    pub next: Option<Digest>,
}

/// A frozen direct deployment and the material used by its exact candidate.
#[derive(Debug)]
pub struct DirectPlan<'a> {
    pub request: &'a Accept,
    pub graph: &'a Graph,
    pub contract: &'a Contract,
    pub shared_projections: BTreeSet<Digest>,
    pub values: &'a BoundValues,
}

/// The next graph and comparison after new material became available.
#[derive(Debug)]
pub struct DirectRevision {
    pub graph: Graph,
    pub contract: Contract,
    pub shared_projections: BTreeSet<Digest>,
    pub values: BoundValues,
}

/// The sealed graph and comparison of a previously admitted direct checkpoint.
#[derive(Clone, Copy, Debug)]
pub struct DirectCheckpoint<'a> {
    pub cursor: Cursor,
    pub graph: &'a Graph,
    pub contract: &'a Contract,
}

/// The checkpoint at which a direct invocation can request a new candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SuccessorReason {
    Material(Blocker),
    BeforeSettlement,
}

/// Read-only successor planning and exact approval in the calling process.
/// The application can configure new executor routes while producing a
/// successor. The session owns dispatch and conditional ledger transitions.
pub trait DirectNegotiator<E: Executor> {
    /// Review the exact candidate digest for a new approval.
    fn approve(&mut self, candidate: Digest) -> Approval;

    /// Derive the next sealed graph and its material from the durable checkpoint.
    /// Returning `None` leaves an unresolved dependency at its checkpoint and
    /// allows final comparison when every admitted effect has completed.
    ///
    /// # Errors
    /// An independent input or a route for the next graph cannot be qualified.
    fn successor(
        &mut self,
        call: &Call,
        checkpoint: &RunView,
        graph: &Graph,
        reason: SuccessorReason,
        executor: &mut E,
    ) -> Result<Option<DirectRevision>, bigip_call::Error>;
}

/// The host's explicit decision for a candidate. Deferral yields no device
/// calls. The session authorizer validates the approval before admission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Approval {
    Deferred,
    Granted { evidence: Digest, valid_until: u64 },
    Denied,
}

/// The bounded result of driving an admitted direct run. The same cursor can
/// be reopened after a return or process interruption.
#[derive(Clone, Debug)]
pub struct DirectResult {
    pub cursor: Cursor,
    pub decision: Decision,
}

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("the principal is not authorised for this estate scope")]
    Denied,
    #[error("the requested action cannot run under the selected driver or checkpoint")]
    Action,
    #[error("the executor returned evidence for another operation")]
    Correlation,
    #[error(transparent)]
    History(#[from] HistoryError),
    #[error(transparent)]
    Execution(#[from] bigip_call::Error),
}

enum DirectStart {
    Admitted(Cursor),
    Deferred { cursor: Cursor, candidate: Digest },
}

/// One caller's bounded driver. All forward effects use the same durable
/// attempt protocol regardless of the driver mode.
pub struct Session<S, A> {
    principal: String,
    authorizer: A,
    history: History<S>,
}

impl<S, A> std::fmt::Debug for Session<S, A> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Session").finish_non_exhaustive()
    }
}

impl<S: ConditionalStore, A: Authorizer> Session<S, A> {
    /// Open using a host-authenticated principal and the shared durable store.
    #[must_use]
    pub const fn open(principal: String, authorizer: A, history: History<S>) -> Self {
        Self {
            principal,
            authorizer,
            history,
        }
    }

    /// Accept or reopen one request under its exact deployment and mode.
    ///
    /// # Errors
    /// Access denied, stale head or conflicting material.
    pub fn accept(&mut self, request: &Accept, mode: DriverMode) -> Result<Cursor, SessionError> {
        self.authorize(Access::Accept(request.deployment))?;
        let version = self.history.version()?;
        let run = match self.history.accept_with_mode(version, request, mode)? {
            Committed::Applied { subject, .. } | Committed::Replay { subject, .. } => subject,
        };
        Ok(Cursor {
            run,
            version: self.history.version()?,
        })
    }

    /// Read the durable run under current access without polling a provider.
    ///
    /// # Errors
    /// Access denied, unknown run or unavailable history.
    pub fn inspect(&mut self, run: Digest) -> Result<RunView, SessionError> {
        self.authorize(Access::Read(run))?;
        Ok(self.history.run_at(run, self.authorizer.now())?)
    }

    /// Explain a bounded page of work in an authorised run at its checkpoint.
    ///
    /// # Errors
    /// Access denied, stale checkpoint, invalid limit or foreign page key.
    pub fn explain(
        &mut self,
        cursor: Cursor,
        after: Option<Digest>,
        limit: usize,
    ) -> Result<Explanation, SessionError> {
        self.authorize(Access::Read(cursor.run))?;
        let run = self.read(cursor)?;
        if !(1..=128).contains(&limit) || after.is_some_and(|key| !run.work.contains_key(&key)) {
            return Err(SessionError::Action);
        }
        let mut entries = run.work.into_iter().filter(|(key, _)| Some(*key) > after);
        let page: Vec<_> = entries.by_ref().take(limit).collect();
        let next = entries
            .next()
            .and_then(|_| page.last().map(|(key, _)| *key));
        Ok(Explanation {
            entries: page,
            next,
        })
    }

    /// Record the host's approval of the exact admitted material.
    ///
    /// # Errors
    /// Access denied, approval scope mismatch or stale checkpoint.
    pub fn admit(&mut self, cursor: Cursor, admission: Admission) -> Result<Cursor, SessionError> {
        self.admit_at(cursor, None, admission)
    }

    /// Approve new material for a run while keeping its completed work.
    ///
    /// # Errors
    /// Missing exact approval, an outstanding attempt, changed successful
    /// work, or a stale candidate or checkpoint.
    pub fn admit_successor(
        &mut self,
        cursor: Cursor,
        previous: Digest,
        admission: Admission,
    ) -> Result<Cursor, SessionError> {
        self.admit_at(cursor, Some(previous), admission)
    }

    fn admit_at(
        &mut self,
        cursor: Cursor,
        previous: Option<Digest>,
        admission: Admission,
    ) -> Result<Cursor, SessionError> {
        self.authorize(Access::Admit {
            run: cursor.run,
            candidate: admission.candidate,
            approval: admission.approval,
            expires: admission.expires,
        })?;
        if cursor.run != admission.run || admission.contract.is_none() {
            return Err(SessionError::Action);
        }
        let command = match previous {
            None => Command::Admit(admission),
            Some(previous) => Command::AdmitSuccessor {
                previous,
                admission,
            },
        };
        self.commit(cursor, &command, self.authorizer.now())
    }

    /// Produce one decision without external I/O. Access is checked for this
    /// run and the expected checkpoint must still be current.
    ///
    /// # Errors
    /// Access denied, unknown run or stale checkpoint.
    pub fn advance(&mut self, cursor: Cursor, limits: &Limits) -> Result<Decision, SessionError> {
        self.authorize(Access::Advance(cursor.run))?;
        let limits = Limits {
            now: self.authorizer.now(),
            ..limits.clone()
        };
        Ok(decision::decide(&self.read(cursor)?, &limits))
    }

    /// Release the selected work or record its bounded worker claim.
    ///
    /// # Errors
    /// The caller, checkpoint, local transition or work scope is ineligible.
    pub fn advance_local(
        &mut self,
        cursor: Cursor,
        command: &Command,
    ) -> Result<Cursor, SessionError> {
        self.authorize(Access::Advance(cursor.run))?;
        let operation = match command {
            Command::Release(release) => release.operation,
            Command::Claim(claim) => claim.operation,
            _ => return Err(SessionError::Action),
        };
        self.authorize(Access::Dispatch {
            run: cursor.run,
            operation,
        })?;
        if !self.read(cursor)?.work.contains_key(&operation) {
            return Err(SessionError::Action);
        }
        self.commit(cursor, command, self.authorizer.now())
    }

    /// Compare and protect the entire approved shared closure in one commit.
    ///
    /// # Errors
    /// Access denied, stale head, missing or surplus projections, or changed
    /// owner evidence.
    pub fn protect_shared(
        &mut self,
        cursor: Cursor,
        needs: &[Need],
    ) -> Result<Cursor, SessionError> {
        self.authorize(Access::Advance(cursor.run))?;
        let requested = needs
            .iter()
            .map(|need| need.projection.identity())
            .collect::<Result<BTreeSet<_>, _>>()?;
        if requested.len() != needs.len() || requested != self.read(cursor)?.shared_projections {
            return Err(SessionError::Action);
        }
        let transition = Digest::of("estate.session-protect-shared", &(cursor.run, needs))
            .map_err(|_| HistoryError::Image)?;
        self.history.protect_shared(
            cursor.version,
            transition,
            cursor.run,
            needs,
            true,
            self.authorizer.now(),
        )?;
        Ok(Cursor {
            version: self.history.version()?,
            ..cursor
        })
    }

    /// Bind one logical operation to a versioned broker route.
    ///
    /// # Errors
    /// Access denied, stale route or checkpoint, target substitution or a
    /// competing worker that still holds its dispatch lease.
    pub fn route(&mut self, cursor: Cursor, route: &Route) -> Result<Cursor, SessionError> {
        self.authorize(Access::Dispatch {
            run: cursor.run,
            operation: route.operation,
        })?;
        if cursor.run != route.run {
            return Err(SessionError::Action);
        }
        self.history.route(
            cursor.version,
            route.identity()?,
            route,
            self.authorizer.now(),
        )?;
        Ok(Cursor {
            version: self.history.version()?,
            ..cursor
        })
    }

    /// Requalify and submit the originally claimed operation at most once.
    ///
    /// # Errors
    /// Access denied, stale claim, qualification or journal failure, or an
    /// unresolved send. Inspect the same attempt after an unresolved send.
    pub fn dispatch(
        &mut self,
        cursor: Cursor,
        operation: Digest,
        worker: &str,
        call: &Call,
        executor: &mut impl Executor,
    ) -> Result<Cursor, SessionError> {
        self.authorize(Access::Dispatch {
            run: cursor.run,
            operation,
        })?;
        let run = self.read(cursor)?;
        let candidate = run
            .candidate
            .filter(|_| run.current_head)
            .ok_or(SessionError::Action)?;
        let record = run.work.get(&operation).ok_or(SessionError::Action)?;
        let Progress::Claimed {
            worker: claimed,
            epoch,
            expires,
        } = &record.progress
        else {
            return Err(SessionError::Action);
        };
        let now = self.authorizer.now();
        if claimed != worker
            || *expires <= now
            || run.approved_until.is_none_or(|expires| expires <= now)
        {
            return Err(SessionError::Action);
        }
        call.check().map_err(bigip_call::Error::from)?;
        let qualification = executor.qualify(call, &record.work)?;
        self.authorize(Access::Dispatch {
            run: cursor.run,
            operation,
        })?;
        call.check().map_err(bigip_call::Error::from)?;
        let id = Digest::of(
            "estate.session-attempt",
            &(operation, worker, *epoch, qualification.evidence),
        )
        .map_err(|_| HistoryError::Image)?;
        let attempt = Attempt {
            operation,
            id,
            worker: worker.into(),
            worker_epoch: *epoch,
            qualification: qualification.evidence,
            target_generation: qualification.target_generation,
            writer_epoch: qualification.writer_epoch,
        };
        let qualification = QualifiedAttempt {
            attempt: attempt.clone(),
            effect: qualification.exact_effect,
            candidate,
            acceptance: run.accepted,
            facts: qualification.facts,
        };
        let begin = if let Some(route) = run.routes.get(&operation) {
            Command::BeginRouted {
                qualification,
                route: route.identity()?,
            }
        } else {
            Command::Begin(qualification)
        };
        let now = self.authorizer.now();
        let transition = transition(cursor, &begin, now)?;
        let Committed::Applied { version, .. } =
            self.history
                .advance(cursor.version, transition, &begin, now)?
        else {
            return Err(SessionError::Action);
        };
        let event = executor.submit(call, &record.work, &attempt)?;
        self.record_event(Cursor { version, ..cursor }, &record.work, &attempt, event)
    }

    /// Inspect one original attempt. This route cannot issue a mutation.
    ///
    /// # Errors
    /// Access denied, stale checkpoint, unavailable evidence or incorrect
    /// correlation from the executor.
    pub fn inspect_attempt(
        &mut self,
        cursor: Cursor,
        operation: Digest,
        call: &Call,
        executor: &mut impl Executor,
    ) -> Result<Cursor, SessionError> {
        self.authorize(Access::Inspect {
            run: cursor.run,
            operation,
        })?;
        let view = self.read(cursor)?;
        let record = view.work.get(&operation).ok_or(SessionError::Action)?;
        let Progress::Outstanding { attempt, task, .. } = &record.progress else {
            return Err(SessionError::Action);
        };
        call.check().map_err(bigip_call::Error::from)?;
        let event = executor.inspect(call, &record.work, attempt, *task)?;
        self.record_event(cursor, &record.work, attempt, event)
    }

    /// Settle the current request with its admitted configuration comparison.
    ///
    /// # Errors
    /// Access denied, stale head or incomplete or different evidence.
    pub fn settle(
        &mut self,
        cursor: Cursor,
        request: &SettlementRequest<'_>,
    ) -> Result<Cursor, SessionError> {
        self.authorize(Access::Advance(cursor.run))?;
        if cursor.run != request.run {
            return Err(SessionError::Action);
        }
        let transition = Digest::of("estate.session-settle", &(cursor.run, &request.cut))
            .map_err(|_| HistoryError::Image)?;
        let request = SettlementRequest {
            now: Time(self.authorizer.now()),
            ..request.clone()
        };
        self.history.settle(cursor.version, transition, &request)?;
        Ok(Cursor {
            version: self.history.version()?,
            ..cursor
        })
    }

    /// Resolve a no-longer-current run's execution exclusions after any
    /// original effects have been inspected.
    ///
    /// # Errors
    /// Access denied, stale checkpoint or unresolved effects.
    pub fn settle_superseded(&mut self, cursor: Cursor) -> Result<Cursor, SessionError> {
        self.authorize(Access::Advance(cursor.run))?;
        let transition = Digest::of("estate.session-settle-superseded", &cursor.run)
            .map_err(|_| HistoryError::Image)?;
        self.history
            .settle_superseded(cursor.version, transition, cursor.run)?;
        Ok(Cursor {
            version: self.history.version()?,
            ..cursor
        })
    }

    /// Open a direct job, bind the exact candidate and drive it within budget.
    /// A completed repeat returns its historical report through the same
    /// bounded decision. A new request needs a new exact approval.
    ///
    /// # Errors
    /// Invalid or conflicting material, denied approval or a problem of the
    /// direct executor or durable history.
    pub fn plan_and_deploy(
        &mut self,
        plan: &DirectPlan<'_>,
        limits: Limits,
        external_calls: usize,
        call: &Call,
        executor: &mut impl Executor,
        approve: impl FnOnce(Digest) -> Approval,
    ) -> Result<DirectResult, SessionError> {
        let cursor = self.accept(plan.request, DriverMode::Direct)?;
        let cursor = match self.start_direct(cursor, plan, approve)? {
            DirectStart::Admitted(cursor) => cursor,
            DirectStart::Deferred { cursor, candidate } => return Ok(deferred(cursor, candidate)),
        };
        self.continue_with(
            cursor,
            limits,
            external_calls,
            call,
            executor,
            Some(plan.contract),
        )
    }

    /// Drive an approved local deployment across late material and verified
    /// stages. Each successor uses the same conditional admission and effect
    /// protocol as an individually driven run. Outstanding effects return to
    /// the caller before any further dispatch or polling.
    ///
    /// # Errors
    /// Access denied, conflicting checkpoint, or failure of a read or effect.
    pub fn plan_and_deploy_negotiated<E: Executor>(
        &mut self,
        plan: &DirectPlan<'_>,
        limits: Limits,
        external_calls: usize,
        call: &Call,
        executor: &mut E,
        negotiator: &mut impl DirectNegotiator<E>,
    ) -> Result<DirectResult, SessionError> {
        let cursor = self.accept(plan.request, DriverMode::Direct)?;
        let work = self.inspect(cursor.run)?;
        if work.settlement.is_some() {
            let decision = self.advance(cursor, &limits)?;
            return Ok(DirectResult { cursor, decision });
        }
        let cursor = match self.start_direct(cursor, plan, |digest| negotiator.approve(digest))? {
            DirectStart::Admitted(cursor) => cursor,
            DirectStart::Deferred { cursor, candidate } => return Ok(deferred(cursor, candidate)),
        };
        self.continue_deployment_negotiated(
            DirectCheckpoint {
                cursor,
                graph: plan.graph,
                contract: plan.contract,
            },
            limits,
            external_calls,
            call,
            executor,
            negotiator,
        )
    }

    /// Reopen an admitted direct checkpoint with its current sealed graph.
    /// A pending original attempt is inspected through the standard driver.
    ///
    /// # Errors
    /// The checkpoint no longer matches the admitted graph and comparison, or
    /// a read, effect, approval or history transition fails.
    pub fn continue_deployment_negotiated<E: Executor>(
        &mut self,
        checkpoint: DirectCheckpoint<'_>,
        mut limits: Limits,
        mut external_calls: usize,
        call: &Call,
        executor: &mut E,
        negotiator: &mut impl DirectNegotiator<E>,
    ) -> Result<DirectResult, SessionError> {
        let DirectCheckpoint {
            mut cursor,
            graph: admitted_graph,
            contract: admitted_contract,
        } = checkpoint;
        self.authorize(Access::Advance(cursor.run))?;
        let admitted = self.read(cursor)?;
        if admitted.graph != Some(admitted_graph.digest())
            || admitted.contract != Some(admitted_contract.digest())
        {
            return Err(HistoryError::Conflict.into());
        }
        let mut revision = None::<DirectRevision>;
        loop {
            let (graph, contract) = revision
                .as_ref()
                .map_or((admitted_graph, admitted_contract), |current| {
                    (&current.graph, &current.contract)
                });
            let result = self.drive(
                cursor,
                &mut limits,
                &mut external_calls,
                call,
                executor,
                None,
            )?;
            cursor = result.cursor;
            let reason = match &result.decision {
                Decision {
                    state: decision::State::NeedsSuccessor(blocker),
                    ..
                } => SuccessorReason::Material(blocker.clone()),
                Decision {
                    action: Some(Action::Settle),
                    ..
                } => SuccessorReason::BeforeSettlement,
                _ => return Ok(result),
            };
            if limits.transitions_left == 0 || external_calls == 0 {
                return Ok(budget(result));
            }
            external_calls -= 1;
            self.authorize(Access::Read(cursor.run))?;
            call.check().map_err(bigip_call::Error::from)?;
            let current = self.read(cursor)?;
            let settling = reason == SuccessorReason::BeforeSettlement;
            let next = negotiator.successor(call, &current, graph, reason, executor)?;
            let Some(next) = next else {
                return if settling {
                    self.drive(
                        cursor,
                        &mut limits,
                        &mut external_calls,
                        call,
                        executor,
                        Some(contract),
                    )
                } else {
                    Ok(result)
                };
            };
            let prior = current.candidate.ok_or(HistoryError::Ineligible)?;
            let candidate = Candidate::from_successor(
                &current,
                graph,
                &next.graph,
                &next.contract,
                next.shared_projections.clone(),
                &next.values,
            )?;
            let digest = candidate.digest();
            match negotiator.approve(digest) {
                Approval::Deferred => return Ok(deferred(cursor, digest)),
                Approval::Denied => return Err(SessionError::Denied),
                Approval::Granted {
                    evidence,
                    valid_until,
                } => {
                    cursor = self.admit_successor(
                        cursor,
                        prior,
                        candidate.admit(digest, evidence, valid_until)?,
                    )?;
                    limits.transitions_left -= 1;
                    revision = Some(next);
                }
            }
        }
    }

    fn start_direct(
        &mut self,
        mut cursor: Cursor,
        plan: &DirectPlan<'_>,
        approve: impl FnOnce(Digest) -> Approval,
    ) -> Result<DirectStart, SessionError> {
        self.authorize(Access::Advance(cursor.run))?;
        let view = self.read(cursor)?;
        let candidate = Candidate::from_contract(
            cursor.run,
            plan.graph,
            plan.contract,
            plan.shared_projections.clone(),
            plan.values,
        )?;
        let exact = candidate.digest();
        if view.candidate.is_none() {
            match approve(exact) {
                Approval::Deferred => {
                    return Ok(DirectStart::Deferred {
                        cursor,
                        candidate: exact,
                    });
                }
                Approval::Denied => return Err(SessionError::Denied),
                Approval::Granted {
                    evidence,
                    valid_until,
                } => {
                    cursor = self.admit(cursor, candidate.admit(exact, evidence, valid_until)?)?;
                }
            }
        } else if view.candidate != Some(exact) {
            return Err(HistoryError::Conflict.into());
        }
        Ok(DirectStart::Admitted(cursor))
    }

    /// Drive an admitted direct run until one bounded stop condition. This
    /// uses the same release, claim, dispatch and inspection as controlled
    /// calls. A newly pending effect returns before another poll. Call
    /// [`Self::settle`] with observations when the result requests settlement.
    ///
    /// # Errors
    /// Access denied, controlled mode, stale checkpoint or an unresolved
    /// operation. The caller can reopen the committed cursor after any error.
    pub fn continue_deployment(
        &mut self,
        cursor: Cursor,
        limits: Limits,
        external_calls: usize,
        call: &Call,
        executor: &mut impl Executor,
    ) -> Result<DirectResult, SessionError> {
        self.continue_with(cursor, limits, external_calls, call, executor, None)
    }

    fn continue_with(
        &mut self,
        cursor: Cursor,
        mut limits: Limits,
        mut external_calls: usize,
        call: &Call,
        executor: &mut impl Executor,
        contract: Option<&Contract>,
    ) -> Result<DirectResult, SessionError> {
        self.drive(
            cursor,
            &mut limits,
            &mut external_calls,
            call,
            executor,
            contract,
        )
    }

    fn drive(
        &mut self,
        mut cursor: Cursor,
        limits: &mut Limits,
        external_calls: &mut usize,
        call: &Call,
        executor: &mut impl Executor,
        contract: Option<&Contract>,
    ) -> Result<DirectResult, SessionError> {
        self.authorize(Access::Advance(cursor.run))?;
        let admitted = self.read(cursor)?;
        if admitted.mode != DriverMode::Direct {
            return Err(SessionError::Action);
        }
        if contract.is_some_and(|contract| admitted.contract != Some(contract.digest())) {
            return Err(HistoryError::Conflict.into());
        }
        loop {
            let decision = self.advance(cursor, limits)?;
            if limits.transitions_left == 0 {
                return Ok(DirectResult { cursor, decision });
            }
            limits.transitions_left -= 1;
            match &decision.action {
                Some(Action::Release { operation }) => {
                    cursor = self.advance_local(
                        cursor,
                        &Command::Release(Release {
                            operation: *operation,
                            facts: limits.facts.clone(),
                        }),
                    )?;
                }
                Some(Action::Claim { operation }) => {
                    let Some(worker) = &limits.worker else {
                        return Ok(DirectResult { cursor, decision });
                    };
                    let run = self.read(cursor)?;
                    let epoch = match &run.work[operation].progress {
                        Progress::Claimed { epoch, .. } => {
                            epoch.checked_add(1).ok_or(SessionError::Action)?
                        }
                        _ => 1,
                    };
                    cursor = self.advance_local(
                        cursor,
                        &Command::Claim(Claim {
                            operation: *operation,
                            worker: worker.clone(),
                            epoch,
                            expires: limits.deadline,
                        }),
                    )?;
                }
                Some(Action::Qualify {
                    operation, worker, ..
                }) if *external_calls >= 2 => {
                    *external_calls -= 2;
                    cursor = self.dispatch(cursor, *operation, worker, call, executor)?;
                    if let Some(wait) = self.stop_on_pending(cursor, *operation, limits)? {
                        return Ok(wait);
                    }
                }
                Some(Action::Inspect { attempt, .. }) if *external_calls >= 1 => {
                    *external_calls -= 1;
                    cursor = self.inspect_attempt(cursor, attempt.operation, call, executor)?;
                    if let Some(wait) = self.stop_on_pending(cursor, attempt.operation, limits)? {
                        return Ok(wait);
                    }
                }
                Some(Action::Qualify { .. } | Action::Inspect { .. }) => {
                    return Ok(budget(DirectResult { cursor, decision }));
                }
                Some(Action::Settle)
                    if let Some(contract) = contract
                        && *external_calls > 0 =>
                {
                    *external_calls -= 1;
                    self.authorize(Access::Read(cursor.run))?;
                    call.check().map_err(bigip_call::Error::from)?;
                    let Some(comparison) = executor.comparison(call, cursor.run, contract)? else {
                        return Ok(DirectResult { cursor, decision });
                    };
                    cursor = self.settle(
                        cursor,
                        &SettlementRequest {
                            run: cursor.run,
                            contract,
                            cut: comparison.cut,
                            readings: &comparison.readings,
                            facts: &limits.facts,
                            now: Time(self.authorizer.now()),
                        },
                    )?;
                    let decision = self.advance(cursor, limits)?;
                    return Ok(DirectResult { cursor, decision });
                }
                Some(Action::Settle) | None => return Ok(DirectResult { cursor, decision }),
            }
        }
    }

    fn stop_on_pending(
        &mut self,
        cursor: Cursor,
        operation: Digest,
        limits: &Limits,
    ) -> Result<Option<DirectResult>, SessionError> {
        let view = self.read(cursor)?;
        if matches!(view.work[&operation].progress, Progress::Outstanding { .. }) {
            let limits = Limits {
                allow_inspection: false,
                ..limits.clone()
            };
            let decision = self.advance(cursor, &limits)?;
            Ok(Some(DirectResult { cursor, decision }))
        } else {
            Ok(None)
        }
    }

    fn record_event(
        &mut self,
        cursor: Cursor,
        work: &Work,
        attempt: &Attempt,
        event: Event,
    ) -> Result<Cursor, SessionError> {
        if event.attempt != attempt.id || event.scope != work.exact_effect {
            return Err(SessionError::Correlation);
        }
        // A send may race another legitimate update. Re-read the shared
        // checkpoint and apply the scoped evidence to its original attempt.
        let version = self.history.version()?;
        self.commit(
            Cursor { version, ..cursor },
            &Command::Observe(event),
            self.authorizer.now(),
        )
    }

    fn authorize(&self, scope: Access) -> Result<(), SessionError> {
        if self.principal.is_empty() || !self.authorizer.allows(&self.principal, scope) {
            return Err(SessionError::Denied);
        }
        Ok(())
    }

    fn read(&mut self, cursor: Cursor) -> Result<RunView, SessionError> {
        let view = self.history.run_at(cursor.run, self.authorizer.now())?;
        if view.version != cursor.version {
            return Err(HistoryError::Stale.into());
        }
        Ok(view)
    }

    fn commit(
        &mut self,
        cursor: Cursor,
        command: &Command,
        now: u64,
    ) -> Result<Cursor, SessionError> {
        let transition = transition(cursor, command, now)?;
        self.history
            .advance(cursor.version, transition, command, now)?;
        Ok(Cursor {
            version: self.history.version()?,
            ..cursor
        })
    }
}

fn transition(cursor: Cursor, command: &Command, now: u64) -> Result<Digest, HistoryError> {
    Digest::of(
        "estate.session-transition",
        &(cursor.run, cursor.version, command, now),
    )
    .map_err(|_| HistoryError::Image)
}

fn deferred(cursor: Cursor, candidate: Digest) -> DirectResult {
    DirectResult {
        cursor,
        decision: Decision {
            version: cursor.version,
            candidate: Some(candidate),
            eligible: Vec::new(),
            action: None,
            state: decision::State::NeedsApproval,
        },
    }
}

fn budget(mut result: DirectResult) -> DirectResult {
    result.decision.action = None;
    result.decision.state = decision::State::Budget;
    result
}

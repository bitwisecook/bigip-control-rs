// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::{Arc, Mutex};

use bigip_call::{Call, Class as ProblemClass, Delivery, Error, Problem};
use bigip_orchestrator::estate::{
    decision::{Action, Blocker, Candidate, Limits, State},
    history::{
        Accept, Attempt, Claim, Command, ConditionalStore, Event, History, HistoryError, Outcome,
        Progress, Release, RunView, SettlementRequest, StorageError, Work,
    },
    session::{
        Access, Approval, Authorizer, Cursor, DirectNegotiator, DirectPlan, DirectRevision,
        DriverMode, Executor, Qualification, RoutedExecutor, Session, SessionError,
        SuccessorReason,
    },
};

use super::{
    BTreeMap, BTreeSet, Class, Contract, Coverage, Cut, Desired, Digest, Expectation, Facet,
    FixturePack, Graph, Output, Reading, Time, ValueType, digest, fixture, json, placement, source,
};

#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Option<Vec<u8>>>>);

impl ConditionalStore for Memory {
    fn read(&mut self) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn compare_and_commit(
        &mut self,
        prior: Option<&[u8]>,
        image: &[u8],
    ) -> Result<bool, StorageError> {
        let mut bytes = self.0.lock().unwrap();
        if bytes.as_deref() != prior {
            return Ok(false);
        }
        *bytes = Some(image.to_vec());
        Ok(true)
    }
}

struct Auth(u64);

impl Authorizer for Auth {
    fn allows(&self, principal: &str, _: Access) -> bool {
        principal == "operator"
    }

    fn now(&self) -> u64 {
        self.0
    }
}

fn session(memory: Memory, principal: &str, now: u64) -> Session<Memory, Auth> {
    Session::open(
        principal.into(),
        Auth(now),
        History::open("fixture".into(), memory).unwrap(),
    )
}

#[derive(Default)]
struct FixtureExecutor {
    sends: Vec<Digest>,
    inspected: Vec<Digest>,
    lose_reply: bool,
    supply_comparison: bool,
}

impl Executor for FixtureExecutor {
    fn qualify(&mut self, _: &Call, work: &Work) -> Result<Qualification, Error> {
        Ok(Qualification {
            exact_effect: work.exact_effect,
            target_generation: work.target_generation,
            writer_epoch: work.writer_epoch,
            evidence: digest("fresh-native-proof"),
            facts: work.facts.clone(),
        })
    }

    fn submit(&mut self, _: &Call, work: &Work, attempt: &Attempt) -> Result<Event, Error> {
        self.sends.push(attempt.id);
        if self.lose_reply {
            return Err(Problem::new(
                ProblemClass::Unavailable,
                "bigip.commit.unknown",
                "lost original reply",
            )
            .delivered(Delivery::MaybeDelivered)
            .into());
        }
        Ok(verified(work, attempt))
    }

    fn inspect(
        &mut self,
        _: &Call,
        work: &Work,
        attempt: &Attempt,
        _: Option<Digest>,
    ) -> Result<Event, Error> {
        self.inspected.push(attempt.id);
        Ok(verified(work, attempt))
    }

    fn comparison(
        &mut self,
        _: &Call,
        _: Digest,
        contract: &Contract,
    ) -> Result<Option<bigip_orchestrator::estate::session::Comparison>, Error> {
        Ok(self.supply_comparison.then(|| {
            let (mut cut, mut readings) = cut_and_readings(contract);
            cut.opened = cut.closed;
            for reading in &mut readings {
                reading.observed = cut.closed;
            }
            bigip_orchestrator::estate::session::Comparison { cut, readings }
        }))
    }
}

fn verified(work: &Work, attempt: &Attempt) -> Event {
    Event {
        id: Digest::of("fixture.applied-on-both-peers", &attempt.id).unwrap(),
        attempt: attempt.id,
        scope: work.exact_effect,
        outcome: Outcome::Verified,
        task: None,
        evidence: digest("qualified-policy-state"),
        outputs: work
            .required_outputs
            .iter()
            .map(|name| (name.clone(), digest(name)))
            .collect(),
    }
}

fn accepted() -> Accept {
    Accept {
        deployment: digest("pair"),
        request: digest("deploy-waf"),
        expected_head: None,
        revision: "7".into(),
        desired: digest("shop@7"),
    }
}

fn limits() -> Limits {
    Limits {
        now: 0,
        deadline: 100,
        transitions_left: 8,
        pause_dispatch: false,
        allow_inspection: true,
        worker: Some("fixture-worker".into()),
        facts: BTreeSet::new(),
    }
}

fn owner_rules() -> (Graph, Contract) {
    owner_rules_with_successor(false)
}

fn owner_rules_with_successor(include_new_owner: bool) -> (Graph, Contract) {
    let mut program = fixture();
    program
        .declarations
        .retain(|declaration| declaration.class == Class::Shared);
    program.relationships.clear();
    program.joins.clear();
    if include_new_owner {
        let mut next = super::unit("http", Class::Shared, super::native("web"));
        next.dependencies
            .push((super::success("waf"), source("/contract/waf")));
        program.declarations.push(next);
    }
    let graph = Graph::compile(&program, &placement("public", "web"), Some(&FixturePack)).unwrap();
    let contract = Contract::freeze(
        &graph,
        graph.units().keys().map(|name| Expectation {
            unit: name.clone(),
            facet: Facet::Running,
            name: "configuration".into(),
            field: "/mode".into(),
            wanted: Desired::Common(json!("blocking")),
            source_instance: "fixture-peer".into(),
            max_age_seconds: 10,
            source: source("/contract/waf"),
        }),
        [],
    )
    .unwrap();
    (graph, contract)
}

fn admit(
    session: &mut Session<Memory, Auth>,
    mode: DriverMode,
    graph: &Graph,
    contract: &Contract,
) -> Cursor {
    let cursor = session.accept(&accepted(), mode).unwrap();
    let candidate = Candidate::from_contract(
        cursor.run,
        graph,
        contract,
        BTreeSet::new(),
        &BTreeMap::new(),
    )
    .unwrap();
    let exact = candidate.digest();
    session
        .admit(
            cursor,
            candidate.admit(exact, digest("approved"), 90).unwrap(),
        )
        .unwrap()
}

fn cut_and_readings(contract: &Contract) -> (Cut, Vec<Reading>) {
    let cut = Cut {
        graph: contract.graph(),
        accepted: accepted().desired,
        fence: digest("cut"),
        opened: Time(12),
        closed: Time(14),
    };
    let readings = contract
        .obligations()
        .map(|key| Reading {
            key: key.clone(),
            cut: cut.fence,
            source: "fixture-peer".into(),
            evidence: format!("peer-proof-{:?}", key.subject.member),
            observed: Time(13),
            current_until: Time(20),
            coverage: Coverage::Complete,
            value: json!({"mode": "blocking"}),
        })
        .collect();
    (cut, readings)
}

fn submit_controlled(
    runner: &mut Session<Memory, Auth>,
    cursor: Cursor,
    operation: Digest,
    call: &Call,
    appliance: &mut FixtureExecutor,
) -> SessionError {
    let paused = Limits {
        pause_dispatch: true,
        ..limits()
    };
    assert_eq!(
        runner.advance(cursor, &paused).unwrap().state,
        State::Paused
    );
    let cursor = runner
        .advance_local(
            cursor,
            &Command::Release(Release {
                operation,
                facts: BTreeSet::new(),
            }),
        )
        .unwrap();
    let cursor = runner
        .advance_local(
            cursor,
            &Command::Claim(Claim {
                operation,
                worker: "fixture-worker".into(),
                epoch: 1,
                expires: 100,
            }),
        )
        .unwrap();
    runner
        .dispatch(cursor, operation, "fixture-worker", call, appliance)
        .unwrap_err()
}

#[test]
fn routed_work_requires_complete_routes_and_the_current_graph_fence() {
    let (graph, contract) = owner_rules();
    let mut runner = session(Memory::default(), "operator", 11);
    let cursor = admit(&mut runner, DriverMode::Direct, &graph, &contract);
    let view = runner.inspect(cursor.run).unwrap();
    let work = &view.work.values().next().unwrap().work;
    let call = Call::new();
    let mut worker = FixtureExecutor::default();
    let mut routes = RoutedExecutor::new(&graph);
    assert_eq!(
        routes.qualify(&call, work).unwrap_err().problem().code,
        "bigip.qualify.capability"
    );
    routes.bind(&["waf"], &mut worker).unwrap();
    let mut stale = work.clone();
    stale.writer_epoch += 1;
    assert_eq!(
        routes.qualify(&call, &stale).unwrap_err().problem().code,
        "bigip.preview.requirements"
    );
    assert_eq!(
        routes.qualify(&call, work).unwrap().exact_effect,
        work.exact_effect
    );
    assert_eq!(view.work.len(), 1);

    let (successor, _) = owner_rules_with_successor(true);
    routes.replace_graph(&successor).unwrap();
    assert_eq!(
        routes.qualify(&call, work).unwrap_err().problem().code,
        "bigip.qualify.capability"
    );
    routes.bind_with(&["http"], "waf").unwrap();
    assert_eq!(
        routes.qualify(&call, work).unwrap_err().problem().code,
        "bigip.preview.requirements"
    );
    let mut changed = work.clone();
    changed.exact_effect = successor.effect("waf").unwrap().unwrap();
    assert_eq!(
        routes.qualify(&call, &changed).unwrap().exact_effect,
        changed.exact_effect
    );
    assert!(routes.bind_with(&["http"], "waf").is_err());
    routes.replace_graph(&graph).unwrap();
    assert!(routes.bind_with(&["http"], "waf").is_err());
    assert_eq!(
        routes.qualify(&call, work).unwrap().exact_effect,
        work.exact_effect
    );
}

#[test]
fn direct_and_controlled_share_the_attempt_and_accepted_report() {
    let (graph, contract) = owner_rules();
    let call = Call::new();
    let (cut, readings) = cut_and_readings(&contract);
    let mut outcomes = Vec::new();
    for mode in [DriverMode::Direct, DriverMode::Controlled] {
        let memory = Memory::default();
        let mut runner = session(memory.clone(), "operator", 11);
        let cursor = admit(&mut runner, mode, &graph, &contract);
        let operation = runner
            .inspect(cursor.run)
            .unwrap()
            .work
            .keys()
            .next()
            .copied()
            .unwrap();
        let mut appliance = FixtureExecutor {
            lose_reply: true,
            ..FixtureExecutor::default()
        };
        let error = if mode == DriverMode::Direct {
            runner
                .continue_deployment(cursor, limits(), 2, &call, &mut appliance)
                .unwrap_err()
        } else {
            assert!(matches!(
                runner.continue_deployment(cursor, limits(), 2, &call, &mut appliance),
                Err(SessionError::Action)
            ));
            submit_controlled(&mut runner, cursor, operation, &call, &mut appliance)
        };
        assert!(matches!(error, SessionError::Execution(_)));
        let mut reopened = session(memory.clone(), "operator", 12);
        let cursor = reopened.accept(&accepted(), mode).unwrap();
        assert!(matches!(
            reopened.advance(cursor, &limits()).unwrap().action,
            Some(Action::Inspect { .. })
        ));
        let cursor = reopened
            .inspect_attempt(cursor, operation, &call, &mut appliance)
            .unwrap();
        assert_eq!(appliance.sends, appliance.inspected);
        assert_eq!(appliance.sends.len(), 1);
        let mut reopened = session(memory, "operator", 14);
        assert_eq!(
            reopened.advance(cursor, &limits()).unwrap().action,
            Some(Action::Settle)
        );
        let request = SettlementRequest {
            run: cursor.run,
            contract: &contract,
            cut: cut.clone(),
            readings: &readings,
            facts: &BTreeSet::new(),
            now: Time(14),
        };
        let incomplete = SettlementRequest {
            readings: &readings[..1],
            ..request.clone()
        };
        assert!(matches!(
            reopened.settle(cursor, &incomplete),
            Err(SessionError::History(HistoryError::Ineligible))
        ));
        let cursor = reopened.settle(cursor, &request).unwrap();
        assert!(matches!(
            reopened.advance(cursor, &limits()).unwrap().state,
            State::Succeeded { .. }
        ));
        outcomes.push((
            appliance.sends,
            reopened.inspect(cursor.run).unwrap().settlement.unwrap(),
        ));
    }
    assert_eq!(outcomes[0], outcomes[1]);
}

#[test]
fn a_successor_uses_a_fresh_approval_and_never_resends_completed_work() {
    let (graph, contract) = owner_rules();
    let (next_graph, next_contract) = owner_rules_with_successor(true);
    let memory = Memory::default();
    let mut runner = session(memory.clone(), "operator", 11);
    let call = Call::new();
    let original = admit(&mut runner, DriverMode::Direct, &graph, &contract);
    let mut appliance = FixtureExecutor::default();
    let completed = runner
        .continue_deployment(original, limits(), 2, &call, &mut appliance)
        .unwrap();
    let observed = runner.inspect(original.run).unwrap();
    assert_eq!(appliance.sends.len(), 1);
    assert_eq!(completed.decision.action, Some(Action::Settle));
    let (&operation, receipt) = observed.work.iter().next().unwrap();
    let candidate = Candidate::from_successor(
        &observed,
        &graph,
        &next_graph,
        &next_contract,
        BTreeSet::new(),
        &BTreeMap::new(),
    )
    .unwrap();
    let previous = observed.candidate.unwrap();
    let fresh = candidate.digest();
    assert_ne!(fresh, previous);
    let mut reopened = session(memory, "operator", 12);
    let cursor = reopened.accept(&accepted(), DriverMode::Direct).unwrap();
    let cursor = reopened
        .admit_successor(
            cursor,
            previous,
            candidate
                .admit(fresh, digest("material-approval"), 95)
                .unwrap(),
        )
        .unwrap();
    let current = reopened.inspect(cursor.run).unwrap();
    assert_eq!(&current.work[&operation], receipt);
    assert_eq!(current.contract, Some(next_contract.digest()));
    let finished = reopened
        .continue_deployment(cursor, limits(), 2, &call, &mut appliance)
        .unwrap();
    assert_eq!(appliance.sends.len(), 2);
    assert_ne!(appliance.sends[0], appliance.sends[1]);
    assert_eq!(finished.decision.action, Some(Action::Settle));
}

fn staged_rules(converge: bool) -> (Graph, Contract) {
    let mut program = fixture();
    program.relationships.clear();
    program.joins.clear();
    let mut stage = super::unit("stage-pool", Class::Stage, super::native("web"));
    stage.outputs.insert(
        "revision".into(),
        Output {
            kind: ValueType::Text,
            required: true,
        },
    );
    program.declarations = vec![stage];
    if converge {
        let mut sync = super::unit("sync-pool", Class::Converge, super::native("web"));
        sync.inputs.insert("bound-revision".into(), ValueType::Text);
        sync.dependencies.push((
            super::Dependency::Consumes {
                producer: "stage-pool".into(),
                output: "revision".into(),
                field: "bound-revision".into(),
            },
            source("/contract/sync"),
        ));
        program.declarations.push(sync);
    }
    let selected = placement("public", "web");
    let mut bypass = program.clone();
    let mut listener = super::unit("published", Class::Service, super::native("web"));
    listener
        .dependencies
        .push((super::success("stage-pool"), source("/contract/bypass")));
    bypass.declarations.push(listener);
    assert!(Graph::compile(&bypass, &selected, Some(&FixturePack)).is_err());
    let graph = Graph::compile(&program, &selected, Some(&FixturePack)).unwrap();
    let contract = Contract::freeze(
        &graph,
        graph.units().keys().map(|name| Expectation {
            unit: name.clone(),
            facet: Facet::Running,
            name: "configuration".into(),
            field: "/mode".into(),
            wanted: Desired::Common(json!("blocking")),
            source_instance: "fixture-peer".into(),
            max_age_seconds: 10,
            source: source("/contract/stage"),
        }),
        [],
    )
    .unwrap();
    (graph, contract)
}

#[test]
fn staged_configuration_requires_a_separately_approved_convergence() {
    let (graph, contract) = staged_rules(false);
    let (finished_graph, finished_contract) = staged_rules(true);
    let memory = Memory::default();
    let mut runner = session(memory.clone(), "operator", 11);
    let cursor = admit(&mut runner, DriverMode::Direct, &graph, &contract);
    let call = Call::new();
    let mut appliance = FixtureExecutor::default();
    let staged = runner
        .continue_deployment(cursor, limits(), 2, &call, &mut appliance)
        .unwrap();
    let old = runner.inspect(cursor.run).unwrap();
    let operation = *old.work.keys().next().unwrap();
    assert_eq!(
        staged.decision.state,
        State::NeedsSuccessor(Blocker::StagedRevision(operation))
    );
    let mut runner = session(memory, "operator", 14);
    let (cut, readings) = cut_and_readings(&contract);
    let settlement = SettlementRequest {
        run: cursor.run,
        contract: &contract,
        cut,
        readings: &readings,
        facts: &BTreeSet::new(),
        now: Time(14),
    };
    assert!(matches!(
        runner.settle(staged.cursor, &settlement),
        Err(SessionError::History(HistoryError::Ineligible))
    ));
    let values = [(
        "sync-pool".into(),
        [(
            "stage-pool".into(),
            [("revision".into(), digest("revision"))].into(),
        )]
        .into(),
    )]
    .into();
    let candidate = Candidate::from_successor(
        &old,
        &graph,
        &finished_graph,
        &finished_contract,
        BTreeSet::new(),
        &values,
    )
    .unwrap();
    let exact = candidate.digest();
    let cursor = runner
        .admit_successor(
            staged.cursor,
            old.candidate.unwrap(),
            candidate.admit(exact, digest("group-review"), 95).unwrap(),
        )
        .unwrap();
    let ready = runner
        .continue_deployment(cursor, limits(), 2, &call, &mut appliance)
        .unwrap();
    assert_eq!(ready.decision.action, Some(Action::Settle));
    assert_eq!(appliance.sends.len(), 2);
    assert_eq!(
        runner.inspect(cursor.run).unwrap().work[&operation],
        old.work[&operation]
    );
}

struct StagedSync {
    approvals: Vec<Digest>,
    defer: bool,
    reasons: Vec<SuccessorReason>,
}

impl DirectNegotiator<FixtureExecutor> for StagedSync {
    fn approve(&mut self, candidate: Digest) -> Approval {
        self.approvals.push(candidate);
        if self.defer && self.approvals.len() == 2 {
            Approval::Deferred
        } else {
            Approval::Granted {
                evidence: digest("approved exact revision"),
                valid_until: 95,
            }
        }
    }

    fn successor(
        &mut self,
        _: &Call,
        checkpoint: &RunView,
        _: &Graph,
        reason: SuccessorReason,
        _: &mut FixtureExecutor,
    ) -> Result<Option<DirectRevision>, Error> {
        self.reasons.push(reason.clone());
        let SuccessorReason::Material(Blocker::StagedRevision(stage)) = reason else {
            assert_eq!(reason, SuccessorReason::BeforeSettlement);
            return Ok(None);
        };
        let Progress::Succeeded { outputs, .. } = &checkpoint.work[&stage].progress else {
            panic!("a successor requires the retained writer receipt");
        };
        let (graph, contract) = staged_rules(true);
        let values = [(
            "sync-pool".into(),
            [(
                "stage-pool".into(),
                [("revision".into(), outputs["revision"])].into(),
            )]
            .into(),
        )]
        .into();
        Ok(Some(DirectRevision {
            graph,
            contract,
            shared_projections: BTreeSet::new(),
            values,
        }))
    }
}

#[test]
fn a_negotiated_direct_call_approves_the_sync_successor_and_settles_without_resending() {
    for defer in [true, false] {
        let (graph, contract) = staged_rules(false);
        let memory = Memory::default();
        let mut runner = session(memory.clone(), "operator", 14);
        let mut appliance = FixtureExecutor {
            supply_comparison: true,
            ..FixtureExecutor::default()
        };
        let plan = DirectPlan {
            request: &accepted(),
            graph: &graph,
            contract: &contract,
            shared_projections: BTreeSet::new(),
            values: &BTreeMap::new(),
        };
        let mut negotiator = StagedSync {
            approvals: Vec::new(),
            defer,
            reasons: Vec::new(),
        };
        let limits = Limits {
            transitions_left: 32,
            ..limits()
        };
        let call = Call::new();
        let result = runner
            .plan_and_deploy_negotiated(
                &plan,
                limits.clone(),
                12,
                &call,
                &mut appliance,
                &mut negotiator,
            )
            .unwrap();
        assert_eq!(negotiator.approvals.len(), 2);
        assert_ne!(negotiator.approvals[0], negotiator.approvals[1]);
        let run = runner.inspect(result.cursor.run).unwrap();
        assert!(matches!(
            negotiator.reasons[0],
            SuccessorReason::Material(Blocker::StagedRevision(_))
        ));
        if defer {
            assert_eq!(result.decision.state, State::NeedsApproval);
            assert_eq!(appliance.sends.len(), 1);
            assert_eq!(run.graph, Some(graph.digest()));
            assert!(run.settlement.is_none());
        } else {
            assert!(matches!(result.decision.state, State::Succeeded { .. }));
            assert_eq!(appliance.sends.len(), 2);
            assert_ne!(appliance.sends[0], appliance.sends[1]);
            assert_eq!(negotiator.reasons[1], SuccessorReason::BeforeSettlement);
            let mut reopened = session(memory, "operator", 15);
            let repeat = reopened
                .plan_and_deploy_negotiated(
                    &plan,
                    limits,
                    0,
                    &call,
                    &mut appliance,
                    &mut negotiator,
                )
                .unwrap();
            assert_eq!(repeat.decision.state, result.decision.state);
            assert_eq!(appliance.sends.len(), 2);
            assert_eq!(negotiator.approvals.len(), 2);
        }
    }
}

#[test]
fn settlement_fences_new_desired_heads_and_reauthorizes_replays() {
    let (graph, contract) = owner_rules();
    let memory = Memory::default();
    let mut runner = session(memory.clone(), "operator", 11);
    let cursor = admit(&mut runner, DriverMode::Direct, &graph, &contract);
    let applied = runner
        .continue_deployment(
            cursor,
            limits(),
            2,
            &Call::new(),
            &mut FixtureExecutor::default(),
        )
        .unwrap();
    assert_eq!(applied.decision.action, Some(Action::Settle));
    let mut runner = session(memory.clone(), "operator", 14);
    let accepted_version = runner.inspect(cursor.run).unwrap().accepted;
    let successor = Accept {
        revision: "8".into(),
        request: digest("deploy-new-waf"),
        desired: digest("shop@8"),
        expected_head: Some(accepted_version),
        ..accepted()
    };
    let new = runner.accept(&successor, DriverMode::Direct).unwrap();
    let (cut, readings) = cut_and_readings(&contract);
    let request = SettlementRequest {
        run: cursor.run,
        contract: &contract,
        cut,
        readings: &readings,
        facts: &BTreeSet::new(),
        now: Time(14),
    };
    assert!(matches!(
        runner.settle(applied.cursor, &request),
        Err(SessionError::History(HistoryError::Stale))
    ));
    let current_checkpoint = Cursor {
        run: cursor.run,
        version: new.version,
    };
    assert!(matches!(
        runner.settle(current_checkpoint, &request),
        Err(SessionError::History(HistoryError::Superseded))
    ));
    assert!(runner.inspect(cursor.run).unwrap().settlement.is_none());
    let mut denied = session(memory, "former-operator", 14);
    assert!(matches!(
        denied.accept(&accepted(), DriverMode::Direct),
        Err(SessionError::Denied)
    ));
    assert!(matches!(
        denied.inspect(cursor.run),
        Err(SessionError::Denied)
    ));
}

#[path = "dns_executor.rs"]
mod dns_executor;

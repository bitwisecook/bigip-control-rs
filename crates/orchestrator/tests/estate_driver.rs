// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use bigip_estate::definitions::Digest;
use bigip_orchestrator::estate::graph::Class;
use bigip_orchestrator::estate::history::{
    Accept, Admission, Attempt, Claim, ClaimedRight, Command, Committed, ConditionalStore, Event,
    History, HistoryError, Outcome, Progress, QualifiedAttempt, Release, StorageError, Work,
};

fn digest(label: &str) -> Digest {
    Digest::of("estate.test.history", &label).unwrap()
}

fn run_id(result: Committed) -> Digest {
    match result {
        Committed::Applied { subject, .. } | Committed::Replay { subject, .. } => subject,
    }
}

#[derive(Clone, Copy)]
enum Fault {
    BeforeWrite,
    AfterWrite,
    Stale,
}

#[derive(Default)]
struct FakeState {
    image: Option<Vec<u8>>,
    fault: Option<Fault>,
}

#[derive(Clone, Default)]
struct FakeStore(Arc<Mutex<FakeState>>);

impl FakeStore {
    fn fail(&self, fault: Fault) {
        self.0.lock().unwrap().fault = Some(fault);
    }
}

impl ConditionalStore for FakeStore {
    fn read(&mut self) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.0.lock().unwrap().image.clone())
    }

    fn compare_and_commit(
        &mut self,
        prior: Option<&[u8]>,
        image: &[u8],
    ) -> Result<bool, StorageError> {
        let mut state = self.0.lock().unwrap();
        let fault = state.fault.take();
        if matches!(fault, Some(Fault::BeforeWrite)) {
            return Err(StorageError::Uncertain);
        }
        if matches!(fault, Some(Fault::Stale)) || state.image.as_deref() != prior {
            return Ok(false);
        }
        state.image = Some(image.to_vec());
        if matches!(fault, Some(Fault::AfterWrite)) {
            return Err(StorageError::Uncertain);
        }
        Ok(true)
    }
}

fn request() -> Accept {
    Accept {
        deployment: digest("shop-deployment"),
        request: digest("run-one"),
        expected_head: None,
        revision: "opaque-f7".into(),
        desired: digest("desired-7"),
    }
}

fn fixture(run: Digest) -> Vec<Command> {
    let owner = digest("install-waf");
    let shop = digest("deploy-shop");
    let owner_work = Work {
        name: "install-waf".into(),
        class: Class::Shared,
        authority: "east-edge".into(),
        target_generation: 19,
        writer_epoch: 7,
        conflict_domains: ["east-edge/Common".into()].into(),
        exact_effect: digest("install-waf-effect"),
        predecessors: BTreeSet::new(),
        consumes: BTreeMap::new(),
        approved_values: BTreeMap::new(),
        output_names: ["installed-policy".into()].into(),
        required_outputs: ["installed-policy".into()].into(),
        facts: BTreeSet::new(),
    };
    let shop_work = Work {
        name: "deploy-shop".into(),
        class: Class::Service,
        exact_effect: digest("deploy-shop-effect"),
        predecessors: [owner].into(),
        consumes: BTreeMap::from([(owner, ["installed-policy".into()].into())]),
        approved_values: BTreeMap::from([(
            owner,
            BTreeMap::from([("installed-policy".into(), digest("policy@12"))]),
        )]),
        output_names: BTreeSet::new(),
        required_outputs: BTreeSet::new(),
        ..owner_work.clone()
    };
    let work = BTreeMap::from([(owner, owner_work), (shop, shop_work)]);
    let graph = digest("desired-graph");
    let candidate = Digest::of("estate.admitted-work", &(run, graph, &work)).unwrap();
    let attempt = Attempt {
        operation: owner,
        id: digest("waf-attempt-one"),
        worker: "worker-east-1".into(),
        worker_epoch: 1,
        qualification: digest("readback-and-approval"),
        target_generation: 19,
        writer_epoch: 7,
    };
    vec![
        Command::Admit(Admission {
            run,
            graph,
            contract: None,
            shared_projections: BTreeSet::new(),
            candidate,
            approval: digest("approval"),
            expires: 200,
            work,
        }),
        Command::Release(Release {
            operation: owner,
            facts: BTreeSet::new(),
        }),
        Command::Claim(Claim {
            operation: owner,
            worker: attempt.worker.clone(),
            epoch: 1,
            expires: 120,
        }),
        Command::Begin(QualifiedAttempt {
            attempt,
            effect: digest("install-waf-effect"),
            candidate,
            acceptance: 1,
            facts: BTreeSet::new(),
        }),
        Command::Observe(Event {
            id: digest("waf-applied-event"),
            attempt: digest("waf-attempt-one"),
            scope: digest("install-waf-effect"),
            outcome: Outcome::Verified,
            task: None,
            evidence: digest("waf-confirmed-on-both-peers"),
            outputs: BTreeMap::from([("installed-policy".into(), digest("policy@12"))]),
        }),
        Command::Retain(ClaimedRight {
            owner: run,
            slot: "east/public-vip".into(),
            generation: 1,
            evidence: digest("exclusive-address"),
        }),
        Command::Release(Release {
            operation: shop,
            facts: BTreeSet::new(),
        }),
    ]
}

fn transition(index: usize) -> Digest {
    digest(&format!("transition-{index}"))
}

#[test]
fn conditional_admission_and_attempts_survive_every_commit_boundary() {
    for before in [true, false] {
        for cut in 0..7 {
            let store = FakeStore::default();
            let mut runner = History::open("east".into(), store.clone()).unwrap();
            let run = run_id(runner.accept(0, &request()).unwrap());
            let commands = fixture(run);
            let mut sends = 0;
            let interrupted_before_send = !before && cut == 3;
            let permitted_steps = if interrupted_before_send {
                4
            } else {
                commands.len()
            };
            for (index, command) in commands.iter().take(permitted_steps).enumerate() {
                let version = runner.version().unwrap();
                if index == cut {
                    store.fail(if before {
                        Fault::BeforeWrite
                    } else {
                        Fault::AfterWrite
                    });
                    assert!(
                        matches!(
                            runner.advance(version, transition(index), command, 100),
                            Err(HistoryError::Store(StorageError::Uncertain))
                        ),
                        "cut {cut} before={before}"
                    );
                    assert!(matches!(
                        runner.version(),
                        Err(HistoryError::Store(StorageError::Uncertain))
                    ));
                    runner = History::open("east".into(), store.clone()).unwrap();
                }
                let committed = runner
                    .advance(version, transition(index), command, 100)
                    .unwrap();
                if index == cut && !before {
                    assert!(matches!(committed, Committed::Replay { .. }));
                }
                if matches!(command, Command::Begin(_))
                    && matches!(committed, Committed::Applied { .. })
                {
                    sends += 1;
                }
                assert!(matches!(
                    runner
                        .advance(version, transition(index), command, 100)
                        .unwrap(),
                    Committed::Replay { .. }
                ));
            }
            assert_eq!(sends, usize::from(!interrupted_before_send));
            if interrupted_before_send {
                assert_eq!(runner.version().unwrap(), 5);
                assert!(matches!(
                    runner
                        .work(digest("install-waf"))
                        .unwrap()
                        .unwrap()
                        .progress,
                    Progress::Outstanding { latest: None, .. }
                ));
                assert_eq!(
                    runner
                        .work(digest("deploy-shop"))
                        .unwrap()
                        .unwrap()
                        .progress,
                    Progress::Admitted
                );
                assert_eq!(runner.right("east/public-vip").unwrap(), None);
                continue;
            }
            assert_eq!(runner.version().unwrap(), 8);
            assert!(matches!(
                runner
                    .work(digest("install-waf"))
                    .unwrap()
                    .unwrap()
                    .progress,
                Progress::Succeeded { .. }
            ));
            assert_eq!(
                runner
                    .work(digest("deploy-shop"))
                    .unwrap()
                    .unwrap()
                    .progress,
                Progress::Released
            );
            assert_eq!(
                runner.right("east/public-vip").unwrap().unwrap().generation,
                1
            );
        }
    }
}

#[test]
fn stale_conditional_write_creates_no_outbox_or_attempt() {
    let store = FakeStore::default();
    let mut runner = History::open("east".into(), store.clone()).unwrap();
    let run = run_id(runner.accept(0, &request()).unwrap());
    store.fail(Fault::Stale);
    assert!(matches!(
        runner.advance(1, transition(0), &fixture(run)[0], 100),
        Err(HistoryError::Stale)
    ));
    assert_eq!(runner.version().unwrap(), 1);
    assert_eq!(runner.work(digest("install-waf")).unwrap(), None);
}

#[test]
fn a_new_head_fences_old_forward_work_but_keeps_the_attempt_inspectable() {
    let mut runner = History::open("east".into(), FakeStore::default()).unwrap();
    let run = run_id(runner.accept(0, &request()).unwrap());
    let commands = fixture(run);
    for (index, command) in commands.iter().take(4).enumerate() {
        runner
            .advance(index as u64 + 1, transition(index), command, 100)
            .unwrap();
    }
    let next = Accept {
        revision: "opaque-A0".into(),
        desired: digest("new-intent"),
        request: digest("run-two"),
        expected_head: Some(1),
        ..request()
    };
    let new_run = run_id(runner.accept(5, &next).unwrap());
    assert_ne!(run, new_run);
    assert!(matches!(
        runner
            .work(digest("install-waf"))
            .unwrap()
            .unwrap()
            .progress,
        Progress::Outstanding { .. }
    ));
    runner.advance(6, transition(4), &commands[4], 103).unwrap();
    assert!(matches!(
        runner.advance(7, transition(6), &commands[6], 104),
        Err(HistoryError::Superseded)
    ));
    assert_eq!(
        runner.head(request().deployment).unwrap().unwrap().run,
        new_run
    );
}

#[test]
fn a_conflicting_receipt_keeps_the_effect_scope_quarantined() {
    let mut runner = History::open("east".into(), FakeStore::default()).unwrap();
    let run = run_id(runner.accept(0, &request()).unwrap());
    let commands = fixture(run);
    for (index, command) in commands.iter().take(5).enumerate() {
        runner
            .advance(index as u64 + 1, transition(index), command, 100)
            .unwrap();
    }
    let Command::Observe(original) = &commands[4] else {
        panic!("expected receipt command");
    };
    let conflict = Command::Observe(Event {
        outcome: Outcome::Refused,
        outputs: BTreeMap::new(),
        ..original.clone()
    });
    runner.advance(6, transition(4), &conflict, 100).unwrap();
    assert!(matches!(
        runner
            .work(digest("install-waf"))
            .unwrap()
            .unwrap()
            .progress,
        Progress::Quarantined { .. }
    ));
    assert!(matches!(
        runner.advance(7, transition(6), &commands[6], 100),
        Err(HistoryError::Ineligible)
    ));
}

#[cfg(unix)]
#[test]
fn a_fresh_process_reopens_the_same_outstanding_attempt() {
    use bigip_orchestrator::estate::history::LocalStore;
    use std::{
        fs, os::unix::fs::DirBuilderExt, path::PathBuf, process::Command as Process,
        time::SystemTime,
    };
    const CHILD: &str = "BIGIP_ESTATE_HISTORY_CHILD_DIRECTORY";
    let key = [93; 32];
    let load = |dir: &std::path::Path| {
        History::open(
            "east".into(),
            LocalStore::open(dir, &key, ["east-edge"]).unwrap(),
        )
        .unwrap()
    };
    if let Some(path) = std::env::var_os(CHILD) {
        let mut runner = load(&PathBuf::from(path));
        assert_eq!(runner.version().unwrap(), 5);
        let work = runner.work(digest("install-waf")).unwrap().unwrap();
        assert!(
            matches!(work.progress, Progress::Outstanding { attempt, .. } if attempt.id == digest("waf-attempt-one"))
        );
        let run = runner.head(request().deployment).unwrap().unwrap().run;
        assert!(matches!(
            runner
                .advance(4, transition(3), &fixture(run)[3], 100)
                .unwrap(),
            Committed::Replay { .. }
        ));
        return;
    }
    let now = bigip_call::clock::wall_time()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory =
        std::env::temp_dir().join(format!("bigip-history-{}-{now}", std::process::id()));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&directory)
        .unwrap();
    {
        let mut runner = load(&directory);
        let run = run_id(runner.accept(0, &request()).unwrap());
        for (index, command) in fixture(run).iter().take(4).enumerate() {
            runner
                .advance(index as u64 + 1, transition(index), command, 100)
                .unwrap();
        }
    }
    let output = Process::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_fresh_process_reopens_the_same_outstanding_attempt",
        ])
        .env(CHILD, &directory)
        .output()
        .unwrap();
    fs::remove_dir_all(&directory).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

use bigip_orchestrator::estate::{
    decision::{Action, Blocker, Limits, State, decide},
    history::BindOutput,
};

fn limits() -> Limits {
    Limits {
        now: 100,
        deadline: 120,
        transitions_left: 8,
        pause_dispatch: false,
        allow_inspection: false,
        worker: None,
        facts: BTreeSet::new(),
    }
}

fn started() -> (History<FakeStore>, Digest, Vec<Command>) {
    let mut runner = History::open("east".into(), FakeStore::default()).unwrap();
    let run = run_id(runner.accept(0, &request()).unwrap());
    let commands = fixture(run);
    for (index, command) in commands.iter().take(4).enumerate() {
        runner
            .advance(index as u64 + 1, transition(index), command, 100)
            .unwrap();
    }
    (runner, run, commands)
}

#[test]
fn task_acceptance_and_lost_reply_keep_one_attempt_and_no_dependent_action() {
    let (mut runner, run, commands) = started();
    let Command::Observe(final_event) = &commands[4] else {
        panic!("expected receipt command");
    };
    let accepted = Event {
        id: digest("waf-task-accepted"),
        task: Some(digest("remote-task-7")),
        outcome: Outcome::Accepted,
        outputs: BTreeMap::new(),
        ..final_event.clone()
    };
    runner
        .advance(5, transition(10), &Command::Observe(accepted.clone()), 100)
        .unwrap();
    let next = decide(&runner.run(run).unwrap(), &limits());
    assert!(
        matches!(next.state, State::WaitingForEvidence(attempt) if attempt.id == digest("waf-attempt-one"))
    );
    assert_eq!(next.eligible, Vec::<Digest>::new());
    assert_eq!(next.action, None);
    assert!(matches!(
        runner.advance(6, transition(20), &commands[6], 100),
        Err(HistoryError::Ineligible)
    ));

    let uncertain = Event {
        id: digest("waf-reply-lost"),
        task: None,
        outcome: Outcome::InDoubt,
        ..accepted
    };
    runner
        .advance(6, transition(11), &Command::Observe(uncertain), 100)
        .unwrap();
    let next = decide(
        &runner.run(run).unwrap(),
        &Limits {
            allow_inspection: true,
            ..limits()
        },
    );
    assert!(
        matches!(next.action, Some(Action::Inspect { attempt, task: Some(task) })
        if attempt.id == digest("waf-attempt-one") && task == digest("remote-task-7"))
    );
    assert_eq!(next.eligible, Vec::<Digest>::new());

    runner.advance(7, transition(4), &commands[4], 100).unwrap();
    let next = decide(&runner.run(run).unwrap(), &limits());
    assert_eq!(next.eligible, vec![digest("deploy-shop")]);
    assert_eq!(
        next.action,
        Some(Action::Release {
            operation: digest("deploy-shop")
        })
    );
    assert!(matches!(
        runner.advance(8, transition(4), &commands[4], 100).unwrap(),
        Committed::Replay { version: 8, .. }
    ));
    assert_eq!(runner.version().unwrap(), 8);
}

#[test]
fn late_values_need_deployment_success_and_can_require_a_successor_candidate() {
    let (mut runner, run, commands) = started();
    let Command::Observe(final_event) = &commands[4] else {
        panic!("expected receipt command");
    };
    let value = BindOutput {
        attempt: final_event.attempt,
        scope: final_event.scope,
        name: "installed-policy".into(),
        value: digest("policy@13"),
        evidence: digest("late-policy-evidence"),
    };
    assert!(matches!(
        runner.advance(5, transition(30), &Command::BindOutput(value.clone()), 100),
        Err(HistoryError::Ineligible)
    ));

    let missing = Event {
        outputs: BTreeMap::new(),
        ..final_event.clone()
    };
    runner
        .advance(5, transition(4), &Command::Observe(missing), 100)
        .unwrap();
    assert!(matches!(
        decide(&runner.run(run).unwrap(), &limits()).state,
        State::NeedsInputs(Blocker::MissingOutput { .. })
    ));
    assert!(matches!(
        runner
            .work(digest("install-waf"))
            .unwrap()
            .unwrap()
            .progress,
        Progress::Succeeded { .. }
    ));
    runner
        .advance(6, transition(30), &Command::BindOutput(value), 100)
        .unwrap();
    let next = decide(&runner.run(run).unwrap(), &limits());
    assert_eq!(
        next.state,
        State::NeedsSuccessor(Blocker::ChangedOutput {
            operation: digest("install-waf"),
            name: "installed-policy".into(),
        })
    );
    assert_eq!(next.action, None);
    assert!(matches!(
        runner.advance(7, transition(6), &commands[6], 100),
        Err(HistoryError::Ineligible)
    ));
}

#[test]
fn a_late_policy_successor_keeps_the_receipt_and_fences_old_work() {
    let (mut runner, run, commands) = started();
    let Command::Observe(original) = &commands[4] else {
        panic!("expected receipt command");
    };
    let accepted = Event {
        outputs: [("installed-policy".into(), digest("policy@13"))].into(),
        ..original.clone()
    };
    runner
        .advance(5, transition(4), &Command::Observe(accepted), 100)
        .unwrap();
    let before = runner.run(run).unwrap();
    let previous = before.candidate.unwrap();
    let producer = digest("install-waf");
    let consumer = digest("deploy-shop");
    let replacement = digest("deploy-shop-with-late-policy");
    let mut work = before.work[&consumer].work.clone();
    work.exact_effect = digest("deploy-shop-effect-with-late-policy");
    work.approved_values
        .get_mut(&producer)
        .unwrap()
        .insert("installed-policy".into(), digest("policy@13"));
    let graph = digest("desired-graph-with-late-policy");
    let work = [
        (producer, before.work[&producer].work.clone()),
        (replacement, work),
    ]
    .into();
    let fingerprint = |work: &BTreeMap<Digest, Work>| {
        let material = Digest::of("estate.admitted-work", &(run, graph, work)).unwrap();
        Digest::of("estate.successor-candidate", &(previous, material)).unwrap()
    };
    let admission = Admission {
        run,
        graph,
        contract: None,
        shared_projections: BTreeSet::new(),
        candidate: fingerprint(&work),
        approval: digest("new-material-approval"),
        expires: 200,
        work,
    };
    let mut unapproved = admission.clone();
    unapproved.candidate = previous;
    assert!(matches!(
        runner.advance(
            6,
            transition(31),
            &Command::AdmitSuccessor {
                previous,
                admission: unapproved
            },
            100
        ),
        Err(HistoryError::Ineligible)
    ));
    let mut missing_producer = admission.clone();
    missing_producer.work.remove(&producer);
    missing_producer.candidate = fingerprint(&missing_producer.work);
    assert!(matches!(
        runner.advance(
            6,
            transition(32),
            &Command::AdmitSuccessor {
                previous,
                admission: missing_producer
            },
            100
        ),
        Err(HistoryError::Ineligible)
    ));
    let successor = Command::AdmitSuccessor {
        previous,
        admission,
    };
    let (mut outstanding, same_run, _) = started();
    assert_eq!(same_run, run);
    assert!(matches!(
        outstanding.advance(5, transition(33), &successor, 100),
        Err(HistoryError::Conflict)
    ));
    runner.advance(6, transition(33), &successor, 100).unwrap();
    let current = runner.run(run).unwrap();
    assert_eq!(current.work[&producer], before.work[&producer]);
    assert!(!current.work.contains_key(&consumer));
    assert_eq!(
        decide(&current, &limits()).action,
        Some(Action::Release {
            operation: replacement
        })
    );
    assert!(matches!(
        runner.advance(7, transition(34), &commands[6], 100),
        Err(HistoryError::Ineligible)
    ));
    assert!(matches!(
        runner.advance(7, transition(33), &successor, 100).unwrap(),
        Committed::Replay { version: 7, .. }
    ));
}

#[test]
fn pausing_preserves_eligibility_and_budget_limits_find_no_action() {
    let (mut runner, run, commands) = started();
    runner.advance(5, transition(4), &commands[4], 100).unwrap();
    let committed = runner.run(run).unwrap();
    let decision = decide(
        &committed,
        &Limits {
            pause_dispatch: true,
            ..limits()
        },
    );
    assert_eq!(decision.eligible, vec![digest("deploy-shop")]);
    assert_eq!(decision.state, State::Paused);
    assert_eq!(decision.action, None);
    let expired = decide(
        &committed,
        &Limits {
            now: 120,
            ..limits()
        },
    );
    assert_eq!(expired.state, State::Budget);
    assert_eq!(expired.action, None);
    assert_eq!(runner.version().unwrap(), committed.version);
}

use bigip_object::ObjectId;
use bigip_orchestrator::estate::history::identity::{
    Alias, AliasKey, CanonicalId, CaseRule, IdentityBinding, IdentityChange, IdentityGrant,
    IdentityScope, Mirror, NativeName, PlacementKey, Subject,
};

fn canonical_id(value: &str) -> CanonicalId {
    CanonicalId {
        issuer: "corp".into(),
        namespace: "services".into(),
        value: value.into(),
    }
}

fn identity_grant(run: Digest) -> IdentityGrant {
    IdentityGrant {
        scope: IdentityScope {
            tenant: "commerce".into(),
            domain: "branch".into(),
        },
        run,
        deployment: request().deployment,
        issuer: "corp".into(),
        namespace: "services".into(),
        permitted_folder: Some("/Commerce".into()),
        allowed_authorities: vec!["east-edge".into(), "cmdb".into(), "ipam".into()],
        case: CaseRule::AsciiFold,
        expires: 200,
    }
}

fn root_subject() -> Subject {
    Subject::Root {
        kind: "workload".into(),
        stable_key: "commerce/shop".into(),
        incarnation: "1".into(),
    }
}

fn record_id(
    runner: &mut History<FakeStore>,
    grant: &IdentityGrant,
    subject: Subject,
    identity: CanonicalId,
) {
    let v = runner.version().unwrap();
    let transition = Digest::of("identity-fixture", &(v, &subject)).unwrap();
    runner
        .record_identity(
            v,
            transition,
            grant,
            &IdentityChange::Bind(IdentityBinding {
                scope: grant.scope.clone(),
                subject,
                identity,
                generation: 1,
                issuing_evidence: digest("verified-issuance"),
            }),
            100,
        )
        .unwrap();
}

#[test]
fn opaque_id_parentage_and_sync_name_survive_new_desired_version() {
    let store = FakeStore::default();
    let mut runner = History::open("east".into(), store.clone()).unwrap();
    let run = run_id(runner.accept(0, &request()).unwrap());
    let grant = identity_grant(run);
    let root = root_subject();
    let child = Subject::Child {
        parent: canonical_id("0048"),
        kind: "listener".into(),
        stable_key: "web".into(),
        incarnation: "1".into(),
    };
    let placement = PlacementKey {
        identity: canonical_id("0901"),
        authority: "east-edge".into(),
        slot: "web".into(),
        member_incarnation: None,
    };
    let name = NativeName {
        placement: placement.clone(),
        object: ObjectId::new("east-edge", "ltm/virtual", "/Commerce/east-edge-0901-web"),
        rule: "commerce.naming".into(),
        revision: "3".into(),
        evidence: digest("name-proof"),
    };
    assert!(matches!(
        runner.record_identity(
            1,
            digest("name-without-id"),
            &grant,
            &IdentityChange::Name(name.clone()),
            100
        ),
        Err(HistoryError::Ineligible)
    ));
    record_id(&mut runner, &grant, root.clone(), canonical_id("0048"));
    record_id(&mut runner, &grant, child.clone(), canonical_id("0901"));
    runner
        .record_identity(
            3,
            digest("bind-name"),
            &grant,
            &IdentityChange::Name(name.clone()),
            100,
        )
        .unwrap();

    let new = Accept {
        revision: "8".into(),
        desired: digest("new-writer"),
        request: digest("shop-new-run"),
        expected_head: Some(1),
        ..request()
    };
    let run = run_id(runner.accept(4, &new).unwrap());
    let mut runner = History::open("east".into(), store).unwrap();
    let grant = identity_grant(run);
    assert_eq!(
        runner
            .identity_for(&grant, &root, 100)
            .unwrap()
            .unwrap()
            .identity,
        canonical_id("0048")
    );
    assert_eq!(
        runner
            .identity_by_value(&grant, &canonical_id("0901"), 100)
            .unwrap()
            .unwrap()
            .subject,
        child
    );
    assert_eq!(
        runner.native_name(&grant, &placement, 100).unwrap(),
        Some(name)
    );
    assert_eq!(
        runner
            .identity_by_value(&grant, &canonical_id("901"), 100)
            .unwrap(),
        None
    );
}

#[test]
fn ambiguous_aliases_and_case_collisions_do_not_overwrite_existing_bindings() {
    let mut runner = History::open("east".into(), FakeStore::default()).unwrap();
    let run = run_id(runner.accept(0, &request()).unwrap());
    let grant = identity_grant(run);
    record_id(&mut runner, &grant, root_subject(), canonical_id("0048"));
    record_id(
        &mut runner,
        &grant,
        Subject::Root {
            kind: "workload".into(),
            stable_key: "commerce/store".into(),
            incarnation: "1".into(),
        },
        canonical_id("0049"),
    );
    let alias = Alias {
        key: AliasKey {
            authority: "cmdb".into(),
            source_incarnation: "prod#1".into(),
            native_scope: "applications".into(),
            kind: "ci".into(),
            native_id: "000912".into(),
            object_incarnation: "3".into(),
        },
        identity: canonical_id("0048"),
        evidence: digest("alias-proof"),
        valid_until: 130,
    };
    runner
        .record_identity(
            3,
            digest("alias-first"),
            &grant,
            &IdentityChange::Link(alias.clone()),
            100,
        )
        .unwrap();
    let competing = Alias {
        identity: canonical_id("0049"),
        ..alias.clone()
    };
    assert!(matches!(
        runner.record_identity(
            4,
            digest("alias-competing"),
            &grant,
            &IdentityChange::Link(competing),
            100
        ),
        Err(HistoryError::Conflict)
    ));
    assert_eq!(
        runner.resolve_alias(&grant, &alias.key, 100).unwrap(),
        Some(canonical_id("0048"))
    );
    assert_eq!(runner.resolve_alias(&grant, &alias.key, 130).unwrap(), None);

    let name = |value, path| NativeName {
        placement: PlacementKey {
            identity: canonical_id(value),
            authority: "east-edge".into(),
            slot: "web".into(),
            member_incarnation: None,
        },
        object: ObjectId::new("east-edge", "ltm/virtual", path),
        rule: "commerce.naming".into(),
        revision: "3".into(),
        evidence: digest("name-proof"),
    };
    runner
        .record_identity(
            4,
            digest("first-native-name"),
            &grant,
            &IdentityChange::Name(name("0048", "/Commerce/Shop")),
            100,
        )
        .unwrap();
    assert!(matches!(
        runner.record_identity(
            5,
            digest("case-collision"),
            &grant,
            &IdentityChange::Name(name("0049", "/Commerce/shop")),
            100
        ),
        Err(HistoryError::Conflict)
    ));
}

#[test]
fn an_unverified_mirror_is_the_only_one_offered_for_repair() {
    let mut runner = History::open("east".into(), FakeStore::default()).unwrap();
    let run = run_id(runner.accept(0, &request()).unwrap());
    let grant = identity_grant(run);
    let identity = canonical_id("0048");
    record_id(&mut runner, &grant, root_subject(), identity.clone());
    let mirror = |target: &str| Mirror {
        identity: identity.clone(),
        target: target.into(),
        field: "selection".into(),
        source_revision: "id@1".into(),
        expected_target: digest("prior-target-revision"),
        material: digest("expected-mirror-value"),
    };
    let cmdb = run_id(
        runner
            .record_identity(
                2,
                digest("cmdb"),
                &grant,
                &IdentityChange::Mirror(mirror("cmdb")),
                100,
            )
            .unwrap(),
    );
    let ipam = run_id(
        runner
            .record_identity(
                3,
                digest("ipam"),
                &grant,
                &IdentityChange::Mirror(mirror("ipam")),
                100,
            )
            .unwrap(),
    );
    let verify = |key, material| IdentityChange::VerifyMirror {
        key,
        material,
        evidence: digest("mirror-readback"),
    };
    runner
        .record_identity(
            4,
            digest("cmdb-complete"),
            &grant,
            &verify(cmdb, digest("expected-mirror-value")),
            100,
        )
        .unwrap();
    assert!(matches!(
        runner.record_identity(
            5,
            digest("ipam-mismatch"),
            &grant,
            &verify(ipam, digest("unverified-effect")),
            100
        ),
        Err(HistoryError::Conflict)
    ));
    assert_eq!(
        runner.pending_mirrors(&grant, &identity, 100).unwrap(),
        vec![(ipam, mirror("ipam"))]
    );
    assert_eq!(
        runner
            .identity_for(&grant, &root_subject(), 100)
            .unwrap()
            .unwrap()
            .identity,
        identity
    );
}

use bigip_orchestrator::estate::history::shared::{
    Inspection, MemberProof, Mode, Need, Projection, Proof as ReleaseProof,
    Release as SharedRelease, Resolution, Retirement, SharedBlocker, UseState,
};

fn accept_owner(runner: &mut History<FakeStore>, name: &str) -> (Digest, Digest) {
    let identity = digest(name);
    let version = runner.version().unwrap();
    let run = run_id(
        runner
            .accept(
                version,
                &Accept {
                    deployment: identity,
                    ..request()
                },
            )
            .unwrap(),
    );
    (identity, run)
}

fn release_projection(owner: Digest, name: &str, material: &str) -> Projection {
    Projection {
        owner,
        definition: digest(name),
        export: name.into(),
        representation: "native-owner-policy".into(),
        native: ObjectId::new("east-edge", "asm/policy", &format!("/Common/{name}")),
        material: digest(material),
        generation: 19,
        members: ["edge-a#1".into(), "edge-b#1".into()].into(),
    }
}

fn proof_for(projection: &Projection) -> ReleaseProof {
    ReleaseProof {
        projection: projection.identity().unwrap(),
        generation: 19,
        epoch: 5,
        complete: true,
        valid_until: 150,
        members: ["edge-a#1", "edge-b#1"]
            .into_iter()
            .map(|name| {
                (
                    name.into(),
                    MemberProof {
                        material: projection.material,
                        active: true,
                        saved: true,
                        reading: digest(name),
                    },
                )
            })
            .collect(),
    }
}

fn demand(projection: Projection, mode: Mode) -> Need {
    let identity = projection.identity().unwrap();
    Need {
        projection,
        mode,
        owner_run: None,
        owner_operation: None,
        evidence: Inspection::Absent {
            projection: identity,
            complete: true,
            observed_until: 150,
            evidence: digest("complete-owner-scope"),
        },
    }
}

fn authorise_waf(runner: &mut History<FakeStore>) -> Need {
    let (owner, owner_run) = accept_owner(runner, "waf-owner");
    let operation = digest("install-waf");
    let mut need = demand(
        release_projection(owner, "protection", "policy@12"),
        Mode::OnDemand,
    );
    let work = Work {
        name: "install-waf".into(),
        class: Class::Shared,
        authority: "east-edge".into(),
        target_generation: 19,
        writer_epoch: 7,
        exact_effect: digest("waf-operation-effect"),
        conflict_domains: ["waf/Common".into()].into(),
        predecessors: BTreeSet::new(),
        consumes: BTreeMap::new(),
        approved_values: BTreeMap::new(),
        facts: BTreeSet::new(),
        output_names: ["protection".into()].into(),
        required_outputs: ["protection".into()].into(),
    };
    let work = BTreeMap::from([(operation, work)]);
    let graph = digest("owner-graph");
    let candidate = Digest::of("estate.admitted-work", &(owner_run, graph, &work)).unwrap();
    let version = runner.version().unwrap();
    runner
        .advance(
            version,
            digest("admit-owner"),
            &Command::Admit(Admission {
                run: owner_run,
                candidate,
                graph,
                contract: None,
                shared_projections: BTreeSet::new(),
                approval: digest("owner-approval"),
                expires: 140,
                work,
            }),
            100,
        )
        .unwrap();
    need.owner_run = Some(owner_run);
    need.owner_operation = Some(operation);
    need
}

fn owner_result(runner: &mut History<FakeStore>, need: &Need, outcome: Outcome) {
    let operation = need.owner_operation.unwrap();
    let owner = runner.run(need.owner_run.unwrap()).unwrap();
    let worker = "owner-worker";
    let attempt = digest("single-owner-attempt");
    let commands = [
        Command::Release(Release {
            operation,
            facts: BTreeSet::new(),
        }),
        Command::Claim(Claim {
            operation,
            worker: worker.into(),
            epoch: 1,
            expires: 120,
        }),
        Command::Begin(QualifiedAttempt {
            attempt: Attempt {
                operation,
                id: attempt,
                worker: worker.into(),
                worker_epoch: 1,
                qualification: digest("owner-qualified"),
                target_generation: 19,
                writer_epoch: 7,
            },
            effect: digest("waf-operation-effect"),
            candidate: owner.candidate.unwrap(),
            acceptance: owner.accepted,
            facts: BTreeSet::new(),
        }),
        Command::Observe(Event {
            id: digest("single-owner-result"),
            attempt,
            scope: digest("waf-operation-effect"),
            outcome,
            task: None,
            evidence: digest("owner-result-evidence"),
            outputs: if outcome == Outcome::Verified {
                BTreeMap::from([("protection".into(), need.projection.material)])
            } else {
                BTreeMap::new()
            },
        }),
    ];
    for (offset, action) in commands.iter().enumerate() {
        runner
            .advance(
                owner.version + offset as u64,
                digest(&format!("owner-transition-{offset}")),
                action,
                100,
            )
            .unwrap();
    }
}

#[test]
fn shared_preflight_refuses_missing_authority_and_unproved_reuse() {
    let mut runner = History::open("east".into(), FakeStore::default()).unwrap();
    let consumer = run_id(runner.accept(0, &request()).unwrap());
    let owner = digest("waf-owner");
    for mode in [
        Mode::OnDemand,
        Mode::Eager,
        Mode::External,
        Mode::Preinstalled,
    ] {
        let need = demand(release_projection(owner, "waf", "waf@12"), mode);
        assert_eq!(
            runner
                .shared_preflight(consumer, true, &[need], 100)
                .unwrap(),
            Err(SharedBlocker::Dependency)
        );
    }
    let mut need = demand(release_projection(owner, "waf", "waf@12"), Mode::OnDemand);
    need.evidence = Inspection::Unknown;
    assert_eq!(
        runner
            .shared_preflight(consumer, true, std::slice::from_ref(&need), 100)
            .unwrap(),
        Err(SharedBlocker::Inputs)
    );
    need.evidence = Inspection::Foreign;
    assert_eq!(
        runner
            .shared_preflight(consumer, true, &[need], 100)
            .unwrap(),
        Err(SharedBlocker::Conflict)
    );
    assert_eq!(runner.version().unwrap(), 1);
}

#[test]
fn failed_shared_owner_prevents_the_entire_consumer_and_retains_prior_owner_success() {
    let mut runner = History::open("east".into(), FakeStore::default()).unwrap();
    let consumer = run_id(runner.accept(0, &request()).unwrap());
    let http = release_projection(digest("platform"), "profile", "http@4");
    let http_proof = proof_for(&http);
    runner
        .reuse_shared(1, digest("reuse-http"), &http, &http_proof, 100)
        .unwrap();
    let mut http_need = demand(http.clone(), Mode::Preinstalled);
    http_need.evidence = Inspection::Present(http_proof);

    let waf = authorise_waf(&mut runner);
    let waf_key = waf.projection.identity().unwrap();
    let complete = [http_need, waf.clone()];
    assert_eq!(
        runner
            .shared_preflight(consumer, true, &complete, 100)
            .unwrap(),
        Ok(vec![
            Resolution::Reuse(http.identity().unwrap()),
            Resolution::Install {
                projection: waf_key,
                owner_run: waf.owner_run.unwrap(),
                operation: waf.owner_operation.unwrap()
            },
        ])
    );
    let version = runner.version().unwrap();
    runner
        .claim_shared(version, digest("claim-waf-once"), &waf, 100)
        .unwrap();
    assert_eq!(
        runner
            .shared_preflight(consumer, true, &complete, 100)
            .unwrap(),
        Ok(vec![
            Resolution::Reuse(http.identity().unwrap()),
            Resolution::Observe(waf_key),
        ])
    );
    owner_result(&mut runner, &waf, Outcome::Refused);

    let version = runner.version().unwrap();
    assert!(matches!(
        runner.publish_shared(
            version,
            digest("cannot-publish-failed-waf"),
            waf_key,
            waf.owner_operation.unwrap(),
            &proof_for(&waf.projection),
            100
        ),
        Err(HistoryError::Ineligible)
    ));
    assert!(matches!(
        runner.protect_shared(
            version,
            digest("no-shop-attach"),
            consumer,
            &complete,
            true,
            100
        ),
        Err(HistoryError::Ineligible)
    ));
    assert_eq!(
        runner
            .shared_use(http.identity().unwrap(), consumer)
            .unwrap(),
        None
    );
    assert_eq!(runner.shared_use(waf_key, consumer).unwrap(), None);
    assert!(matches!(
        runner.shared_release(http.identity().unwrap()).unwrap(),
        Some(SharedRelease::Active { .. })
    ));
    assert_eq!(runner.work(digest("deploy-shop")).unwrap(), None);
}

#[test]
fn shared_promotion_checks_peer_proof_and_fences_retirement_with_a_pending_use() {
    let mut runner = History::open("east".into(), FakeStore::default()).unwrap();
    let consumer = run_id(runner.accept(0, &request()).unwrap());
    let mut waf = authorise_waf(&mut runner);
    let key = waf.projection.identity().unwrap();
    let version = runner.version().unwrap();
    runner
        .claim_shared(version, digest("claim-waf-once"), &waf, 100)
        .unwrap();
    owner_result(&mut runner, &waf, Outcome::Verified);
    let version = runner.version().unwrap();
    let mut partial = proof_for(&waf.projection);
    partial.members.remove("edge-b#1");
    assert!(matches!(
        runner.publish_shared(
            version,
            digest("missing-peer"),
            key,
            waf.owner_operation.unwrap(),
            &partial,
            100
        ),
        Err(HistoryError::Ineligible)
    ));
    let proof = proof_for(&waf.projection);
    let promotion = digest("publish-waf");
    let operation = waf.owner_operation.unwrap();
    runner
        .publish_shared(version, promotion, key, operation, &proof, 100)
        .unwrap();
    assert!(matches!(
        runner
            .publish_shared(version, promotion, key, operation, &proof, 100)
            .unwrap(),
        Committed::Replay { .. }
    ));
    waf.evidence = Inspection::Present(proof);
    runner
        .protect_shared(
            version + 1,
            digest("shop-pending-use"),
            consumer,
            &[waf.clone()],
            true,
            100,
        )
        .unwrap();
    assert_eq!(
        runner.shared_use(key, consumer).unwrap().unwrap().state,
        UseState::Pending
    );
    let retirement = Retirement {
        owner_run: waf.owner_run.unwrap(),
        projection: key,
        expected_epoch: 5,
        complete: true,
        has_external_users: false,
        observed_until: 140,
        evidence: digest("no-external-users"),
    };
    assert!(matches!(
        runner.begin_shared_retirement(version + 2, digest("retire-waf"), &retirement, 100),
        Err(HistoryError::Conflict)
    ));
}

#[test]
fn no_consumer_can_release_until_the_entire_approved_shared_set_is_protected() {
    let mut runner = History::open("east".into(), FakeStore::default()).unwrap();
    let consumer = run_id(runner.accept(0, &request()).unwrap());
    let needs = [("profile", "http@4"), ("protection", "waf@12")].map(|(export, material)| {
        let projection = release_projection(digest(export), export, material);
        let proof = proof_for(&projection);
        let version = runner.version().unwrap();
        runner
            .reuse_shared(version, digest(export), &projection, &proof, 100)
            .unwrap();
        Need {
            evidence: Inspection::Present(proof),
            ..demand(projection, Mode::Preinstalled)
        }
    });
    let projections: BTreeSet<_> = needs
        .iter()
        .map(|need| need.projection.identity().unwrap())
        .collect();
    let graph = digest("shop-graph");
    let contract = digest("shop-contract");
    let operation = digest("deploy-shop");
    let Command::Admit(mut admission) = fixture(consumer).remove(0) else {
        panic!("expected admission");
    };
    admission.work.retain(|key, _| *key == operation);
    let deploy = admission.work.get_mut(&operation).unwrap();
    deploy.predecessors.clear();
    deploy.consumes.clear();
    deploy.approved_values.clear();
    admission.graph = graph;
    admission.contract = Some(contract);
    admission.shared_projections = projections;
    admission.candidate = Digest::of(
        "estate.admitted-work",
        &(
            consumer,
            graph,
            contract,
            &admission.shared_projections,
            &admission.work,
        ),
    )
    .unwrap();
    let release = Command::Release(Release {
        operation,
        facts: BTreeSet::new(),
    });
    runner
        .advance(3, digest("admit-shop"), &Command::Admit(admission), 100)
        .unwrap();
    for (index, scope) in [&needs[..1], &needs[..]].into_iter().enumerate() {
        let version = runner.version().unwrap();
        assert!(matches!(
            runner.advance(version, digest("release-shop"), &release, 100),
            Err(HistoryError::Ineligible)
        ));
        assert_eq!(
            runner.work(operation).unwrap().unwrap().progress,
            Progress::Admitted
        );
        runner
            .protect_shared(version, transition(20 + index), consumer, scope, true, 100)
            .unwrap();
    }
    let version = runner.version().unwrap();
    let proposed = bigip_orchestrator::estate::decision::decide(
        &runner.run_at(consumer, 100).unwrap(),
        &limits(),
    );
    assert_eq!(
        proposed.action,
        Some(bigip_orchestrator::estate::decision::Action::Release { operation })
    );
    runner
        .advance(version, digest("release-shop"), &release, 100)
        .unwrap();
    let claim = Command::Claim(Claim {
        operation,
        worker: "east".into(),
        epoch: 1,
        expires: 190,
    });
    assert!(matches!(
        runner.advance(version + 1, digest("claim-expired-shared"), &claim, 150),
        Err(HistoryError::Ineligible)
    ));
}

#[path = "estate_driver/publication.rs"]
mod publication;

#[path = "estate_driver/routes.rs"]
mod routes;

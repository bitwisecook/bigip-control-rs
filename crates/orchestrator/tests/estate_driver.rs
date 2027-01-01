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

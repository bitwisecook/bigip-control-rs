// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_orchestrator::estate::history::routes::Route;

use super::{
    BTreeSet, Claim, Command, Committed, FakeStore, History, HistoryError, Progress, Release,
    digest, fixture, request, run_id,
};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the test keeps the broker, worker and durable attempt interleaving in view"
)]
fn broker_replacement_and_worker_expiry_preserve_the_original_effect_scope() {
    let store = FakeStore::default();
    let mut runner = History::open("fixture".into(), store.clone()).unwrap();
    let run = run_id(runner.accept(0, &request()).unwrap());
    let commands = fixture(run);
    runner
        .advance(1, digest("admit"), &commands[0], 100)
        .unwrap();
    let operation = digest("install-waf");
    let committed = runner.work(operation).unwrap().unwrap().work;
    let candidate = runner.run(run).unwrap().candidate.unwrap();
    let first = Route {
        run,
        candidate,
        operation,
        effect: committed.exact_effect,
        authority: committed.authority.clone(),
        target_generation: committed.target_generation,
        writer_epoch: committed.writer_epoch,
        broker: "broker-a".into(),
        broker_epoch: 1,
        worker: "worker-east-1".into(),
        expires: 110,
    };
    let first_identity = first.identity().unwrap();
    runner.route(2, first_identity, &first, 100).unwrap();
    assert!(matches!(
        runner.route(3, first_identity, &first, 100),
        Ok(Committed::Replay { .. })
    ));
    runner
        .advance(
            3,
            digest("release"),
            &Command::Release(Release {
                operation,
                facts: BTreeSet::new(),
            }),
            100,
        )
        .unwrap();
    runner
        .advance(
            4,
            digest("claim"),
            &Command::Claim(Claim {
                operation,
                worker: first.worker.clone(),
                epoch: 1,
                expires: 110,
            }),
            100,
        )
        .unwrap();
    let moved = Route {
        authority: "east-substitute".into(),
        broker_epoch: 2,
        ..first.clone()
    };
    assert!(matches!(
        runner.route(5, moved.identity().unwrap(), &moved, 110),
        Err(HistoryError::Ineligible)
    ));
    let replacement = Route {
        broker: "broker-b".into(),
        broker_epoch: 2,
        worker: "worker-east-2".into(),
        expires: 130,
        ..first.clone()
    };
    assert!(matches!(
        runner.route(5, replacement.identity().unwrap(), &replacement, 109),
        Err(HistoryError::Ineligible)
    ));
    runner
        .route(5, replacement.identity().unwrap(), &replacement, 110)
        .unwrap();
    drop(runner);
    let mut runner = History::open("fixture".into(), store).unwrap();
    let ledger = runner.run(run).unwrap();
    assert_eq!(ledger.routes[&operation], replacement);
    let Command::Begin(original) = &commands[3] else {
        panic!("expected unconsumed attempt");
    };
    let mut qualification = original.clone();
    qualification.attempt.worker.clone_from(&replacement.worker);
    qualification.attempt.worker_epoch = 2;
    runner
        .advance(
            6,
            digest("claim-new"),
            &Command::Claim(Claim {
                operation,
                worker: replacement.worker.clone(),
                epoch: 2,
                expires: 130,
            }),
            111,
        )
        .unwrap();
    assert!(matches!(
        runner.advance(
            7,
            digest("old-broker"),
            &Command::BeginRouted {
                qualification: qualification.clone(),
                route: first_identity
            },
            112
        ),
        Err(HistoryError::Ineligible)
    ));
    assert!(matches!(
        runner.advance(
            7,
            digest("bypass"),
            &Command::Begin(qualification.clone()),
            112
        ),
        Err(HistoryError::Ineligible)
    ));
    let permit = Command::BeginRouted {
        qualification,
        route: replacement.identity().unwrap(),
    };
    assert!(matches!(
        runner.advance(7, digest("new-permit"), &permit, 112),
        Ok(Committed::Applied { .. })
    ));
    assert!(matches!(
        runner.advance(8, digest("new-permit"), &permit, 112),
        Ok(Committed::Replay { .. })
    ));
    let after_submit = Route {
        broker_epoch: 3,
        expires: 140,
        ..replacement
    };
    assert!(matches!(
        runner.route(8, after_submit.identity().unwrap(), &after_submit, 132),
        Err(HistoryError::Ineligible)
    ));
    assert!(matches!(
        runner.work(operation).unwrap().unwrap().progress,
        Progress::Outstanding { .. }
    ));
}

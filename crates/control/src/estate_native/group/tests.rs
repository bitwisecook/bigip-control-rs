// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_adaptor::baseline::ha::{
    Convergence, DeltaEntry, GroupAudit, GroupKind, GroupStatus, ReviewedPoolBalancing, Revision,
};
use bigip_orchestrator::estate::{Authority, AuthorityKind, qualification::MemberIdentity};

use super::*;

fn digest(label: &str) -> Digest {
    Digest::of("estate.test.group-effect", &label).unwrap()
}

fn review() -> ReviewedConfigSync {
    let member = |name: &str| MemberIdentity {
        name: name.into(),
        physical_id: format!("fixture-{name}"),
        incarnation: "test".into(),
        failure_domain: format!("rack-{name}"),
    };
    let revision = |id| Revision {
        originator: "/Common/writer".into(),
        id,
        device_data_id: 1,
        timestamp: id,
    };
    let intent = GroupSync {
        writer: "a".into(),
        previous: revision(1),
        target: GroupAudit {
            group: "/Common/pair".into(),
            peers: BTreeMap::from([
                ("a".into(), "/Common/writer".into()),
                ("b".into(), "/Common/peer".into()),
            ]),
            expected: revision(2),
        },
    };
    let delta = Delta {
        group: intent.target.group.clone(),
        writer: "a".into(),
        previous: intent.previous.clone(),
        pending: intent.target.expected.clone(),
        complete: true,
        entries: [DeltaEntry::empty_pool_created(
            "/P/shop",
            "approved",
            ReviewedPoolBalancing::RoundRobin,
        )]
        .into(),
    };
    ReviewedConfigSync::new(
        "group".into(),
        "pair".into(),
        "commerce".into(),
        AuthorityStamp {
            authority: "edge".into(),
            target_generation: 19,
            writer_epoch: 7,
            layout: Authority {
                kind: AuthorityKind::Ltm,
                writer: "a".into(),
                members: ["a".into(), "b".into()].into(),
            },
            physical: [member("a"), member("b")].into(),
        },
        intent,
        delta,
    )
    .unwrap()
}

#[test]
fn group_receipts_keep_missing_or_incomplete_native_evidence_unsettled() {
    let route = Route {
        review: review(),
        class: UnitClass::Service,
        emits_convergence: true,
    };
    let mut work = Work {
        name: "group".into(),
        class: UnitClass::Service,
        authority: "edge".into(),
        target_generation: 19,
        writer_epoch: 7,
        exact_effect: digest("review"),
        conflict_domains: BTreeSet::new(),
        predecessors: BTreeSet::new(),
        consumes: BTreeMap::new(),
        approved_values: BTreeMap::new(),
        output_names: [CONFIG_SYNC_CONVERGENCE.into()].into(),
        required_outputs: [CONFIG_SYNC_CONVERGENCE.into()].into(),
        facts: BTreeSet::new(),
    };
    let attempt = Attempt {
        operation: digest("op"),
        id: digest("attempt"),
        worker: "test".into(),
        worker_epoch: 1,
        qualification: digest("before"),
        target_generation: work.target_generation,
        writer_epoch: work.writer_epoch,
    };
    let missing = observed(&route, &work, &attempt, None).unwrap();
    assert_eq!(missing.outcome, Outcome::InDoubt);
    let mut record = Record {
        id: id_for(&attempt.id.to_string()),
        intent: route.review.intent.clone(),
        delta: Some(route.review.delta.clone()),
        state: State::Attempted,
        acknowledged: false,
        evidence: None,
    };
    let pending = observed(&route, &work, &attempt, Some(record.clone())).unwrap();
    assert_eq!(pending.outcome, Outcome::InDoubt);
    record.state = State::Satisfied;
    record.evidence = Some(Convergence {
        expected: route.review.intent.target.expected.clone(),
        peers: BTreeMap::new(),
        converged: true,
    });
    assert!(observed(&route, &work, &attempt, Some(record.clone())).is_err());
    let target = &route.review.intent.target;
    let reports = target
        .inspect(|authority, group| {
            Ok::<_, Problem>(GroupStatus {
                local: target.peers[authority].clone(),
                group: group.into(),
                auto_sync: Some(false),
                full_load_on_sync: Some(false),
                kind: Some(GroupKind::SyncOnly),
                members: target
                    .peers
                    .values()
                    .map(|name| (name.clone(), Some(target.expected.clone())))
                    .collect(),
            })
        })
        .unwrap();
    record.evidence = Some(reports.clone());
    let verified = observed(&route, &work, &attempt, Some(record)).unwrap();
    assert_eq!(verified.outcome, Outcome::Verified);
    let output = verified.outputs[CONFIG_SYNC_CONVERGENCE];
    let producer = digest("converged-stage");
    work.consumes
        .insert(producer, [CONFIG_SYNC_CONVERGENCE.into()].into());
    assert!(check_predecessor(&work, &reports).is_err());
    work.approved_values
        .insert(producer, [(CONFIG_SYNC_CONVERGENCE.into(), output)].into());
    check_predecessor(&work, &reports).unwrap();
    let mut different = reports;
    different.expected.id += 1;
    assert!(check_predecessor(&work, &different).is_err());
}

#[test]
fn staged_group_dispatch_requires_the_retained_exact_receipt() {
    let fixture = review();
    let authority = fixture.authority;
    let mut revision = StagedNativeRevision {
        authority: authority.clone(),
        owner: fixture.owner,
        stage: "pool".into(),
        intent: fixture.intent,
        delta: fixture.delta,
        receipt: digest("new-stage"),
    };
    revision.receipt = revision.digest().unwrap();
    let saved = revision.stored().unwrap();
    let retained = StagedNativeRevision::reopen(&saved, revision.receipt(), &authority).unwrap();
    let mut changed = saved;
    let first = &mut changed["delta"]["entries"][0]["after"][0];
    *first = serde_json::json!(first.as_u64().unwrap() ^ 1);
    assert!(StagedNativeRevision::reopen(&changed, revision.receipt(), &authority).is_err());

    let receipt = retained.receipt();
    let effect = digest("exact-convergence");
    let producer = digest("writer-stage");
    let routes = [(
        effect,
        Route {
            review: ReviewedConfigSync::from_staged_revision(
                "group".into(),
                "pair".into(),
                retained,
            )
            .unwrap(),
            class: UnitClass::Converge,
            emits_convergence: false,
        },
    )]
    .into();
    let mut work = Work {
        name: "group".into(),
        class: UnitClass::Converge,
        authority: authority.authority,
        target_generation: authority.target_generation,
        writer_epoch: authority.writer_epoch,
        conflict_domains: BTreeSet::new(),
        exact_effect: effect,
        predecessors: [producer].into(),
        consumes: [(producer, [STAGED_REVISION.into()].into())].into(),
        approved_values: BTreeMap::new(),
        output_names: BTreeSet::new(),
        required_outputs: BTreeSet::new(),
        facts: BTreeSet::new(),
    };
    assert!(selected(&routes, &work).is_err());
    work.approved_values
        .insert(producer, [(STAGED_REVISION.into(), receipt)].into());
    assert!(selected(&routes, &work).is_ok());
}

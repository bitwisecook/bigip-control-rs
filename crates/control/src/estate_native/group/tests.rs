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
    let work = Work {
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
    record.evidence = Some(reports);
    let verified = observed(&route, &work, &attempt, Some(record)).unwrap();
    assert_eq!(verified.outcome, Outcome::Verified);
    assert!(verified.outputs.contains_key(CONFIG_SYNC_CONVERGENCE));
}

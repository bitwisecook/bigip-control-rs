// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{
    Authority, AuthorityKind, Placement, Unit,
    definitions::{Digest, DocumentRole, Location, Position, read_stream},
    inventory::Time,
    placement::qualification::{
        AuthorityStamp, Candidate, Exposure, MemberIdentity, PathProof, Population, Proposal,
        QualificationError, Reason, RequiredPath, Requirements, Slot,
    },
};

fn pin(name: &str) -> Digest {
    read_stream(
        "placement.yaml",
        &format!("snapshot: {name}@1\nscope: {{domain: fixture}}"),
        &[DocumentRole::Snapshot],
    )
    .unwrap()[0]
        .digest()
}

fn location(path: &str) -> Location {
    Location {
        file: "estate.yaml".into(),
        document: 1,
        path: path.into(),
        position: Position { line: 1, column: 1 },
    }
}

fn option(name: &str, role: &str, site: &str, domains: [&str; 2]) -> Candidate {
    let member = |suffix, domain: &str| MemberIdentity {
        name: format!("{name}-{suffix}"),
        physical_id: format!("vm-{name}-{suffix}"),
        incarnation: "4".into(),
        failure_domain: domain.into(),
    };
    let physical = BTreeSet::from([member("a", domains[0]), member("b", domains[1])]);
    Candidate {
        stamp: AuthorityStamp {
            authority: name.into(),
            target_generation: 4,
            writer_epoch: 7,
            layout: Authority {
                kind: AuthorityKind::Ltm,
                writer: format!("{name}-a"),
                members: physical.iter().map(|member| member.name.clone()).collect(),
            },
            physical,
        },
        site: site.into(),
        roles: [role.into()].into(),
        exposure: [Exposure::Public].into(),
        capabilities: ["waf.enforce".into()].into(),
        available: BTreeMap::from([("listeners".into(), 1)]),
        valid_until: Time(120),
    }
}

fn fixture() -> (Requirements, Population, Proposal, Placement) {
    let population = pin("east-inventory");
    let assignment = pin("shop-pair");
    let ingress = option(
        "east-ingress",
        "public-ingress",
        "east",
        ["rack-1", "rack-2"],
    );
    let web = option(
        "east-backend",
        "protected-web",
        "east",
        ["rack-3", "rack-4"],
    );
    let authority = |candidate: &Candidate| candidate.stamp.authority.clone();
    let site = |role: &str| Slot {
        site: "east".into(),
        role: role.into(),
        exposure: Exposure::Public,
        capabilities: ["waf.enforce".into()].into(),
        min_members: 2,
        spread_group: Some("east-public".into()),
        capacity: BTreeMap::from([("listeners".into(), 1)]),
        source: location(&format!("/spec/roles/{role}")),
    };
    let route = RequiredPath {
        from_slot: "front".into(),
        to_slot: "web".into(),
        purpose: "web-handoff".into(),
        source_space: "edge-transit".into(),
        destination_space: "web-private".into(),
        sources: ["192.0.2.61".parse().unwrap()].into(),
        forward: vec!["east-gateway".into()],
        return_hops: vec!["east-gateway".into()],
        source_instance: "inventory-east".into(),
        source: location("/spec/paths/public"),
    };
    let proof = PathProof {
        from: authority(&ingress),
        to: authority(&web),
        purpose: route.purpose.clone(),
        source_space: route.source_space.clone(),
        destination_space: route.destination_space.clone(),
        sources: route.sources.clone(),
        forward: route.forward.clone(),
        return_hops: route.return_hops.clone(),
        source_instance: route.source_instance.clone(),
        revision: "inventory@100".into(),
        attachment_generation: 12,
        expires: Time(120),
    };
    let spec = Requirements {
        application: "commerce/shop".into(),
        assignment,
        population,
        selection_epoch: 8,
        slots: BTreeMap::from([
            ("front".into(), site("public-ingress")),
            ("web".into(), site("protected-web")),
        ]),
        paths: vec![route],
    };
    let proposal = Proposal {
        assignment,
        population,
        selection_epoch: 8,
        selected: BTreeMap::from([
            ("front".into(), ingress.stamp.clone()),
            ("web".into(), web.stamp.clone()),
        ]),
    };
    let mut legacy = Placement {
        application: "commerce/shop".into(),
        ..Placement::default()
    };
    for candidate in [&ingress, &web] {
        let unit = Unit {
            name: authority(candidate),
            devices: candidate.stamp.layout.members.iter().cloned().collect(),
            labels: BTreeMap::from([("site".into(), "east".into())]),
            ..Unit::default()
        };
        legacy
            .roles
            .insert(candidate.roles.first().unwrap().clone(), vec![unit]);
        legacy
            .authorities
            .insert(authority(candidate), candidate.stamp.layout.clone());
    }
    let sources = Population {
        identity: population,
        complete: true,
        authorities: BTreeMap::from([(authority(&ingress), ingress), (authority(&web), web)]),
        paths: BTreeMap::from([(
            (proof.from.clone(), proof.to.clone(), proof.purpose.clone()),
            proof,
        )]),
    };
    (spec, sources, proposal, legacy)
}

#[test]
fn the_stock_selector_and_a_supplied_cohort_have_the_same_proof() {
    let (spec, sources, proposal, legacy) = fixture();
    let stock = spec.validate_stock(&sources, &legacy, Time(100)).unwrap();
    let supplied = spec.validate(&sources, proposal, Time(100)).unwrap();
    assert_eq!(stock.proposal(), supplied.proposal());
    assert_eq!(stock.paths(), supplied.paths());
    assert_eq!(stock.digest(), supplied.digest());
}

#[test]
fn public_only_inventory_cannot_satisfy_a_private_listener() {
    let (mut spec, sources, proposal, legacy) = fixture();
    spec.slots.get_mut("web").unwrap().exposure = Exposure::Private;
    for answer in [
        spec.validate_stock(&sources, &legacy, Time(100)),
        spec.validate(&sources, proposal, Time(100)),
    ] {
        assert!(
            matches!(answer, Err(QualificationError::Rejected { reason: Reason::Exposure, slot, .. }) if slot == "web")
        );
    }
}

#[test]
fn a_newer_source_revision_does_not_make_the_wrong_source_path_eligible() {
    let (spec, mut sources, proposal, _) = fixture();
    let proof = sources.paths.values_mut().next().unwrap();
    proof.revision = "inventory@101".into();
    proof.source_space = "management".into();
    assert!(matches!(
        spec.validate(&sources, proposal, Time(110)),
        Err(QualificationError::Rejected { reason: Reason::WrongPath, source_at, .. })
            if source_at.path == "/spec/paths/public"
    ));
}

#[test]
fn stock_and_worker_proposals_reject_the_same_ineligible_target() {
    for reason in [
        Reason::IncompleteCapability,
        Reason::WrongScope,
        Reason::FailureDomain,
    ] {
        let (spec, mut sources, mut proposal, legacy) = fixture();
        let web = sources.authorities.get_mut("east-backend").unwrap();
        match reason {
            Reason::IncompleteCapability => web.capabilities.clear(),
            Reason::WrongScope => web.site = "west".into(),
            Reason::FailureDomain => {
                let first = web.stamp.physical.pop_first().unwrap();
                web.stamp.physical.insert(MemberIdentity {
                    failure_domain: "rack-1".into(),
                    ..first
                });
            }
            _ => unreachable!(),
        }
        proposal.selected.insert("web".into(), web.stamp.clone());
        let worker = proposal.clone();
        let expected = QualificationError::Rejected {
            reason,
            slot: "web".into(),
            source_at: Box::new(location("/spec/roles/protected-web")),
        };
        assert_eq!(
            spec.validate_stock(&sources, &legacy, Time(100))
                .unwrap_err(),
            expected
        );
        assert_eq!(
            spec.validate(&sources, proposal, Time(100)).unwrap_err(),
            expected
        );
        assert_eq!(
            spec.validate(&sources, worker, Time(100)).unwrap_err(),
            expected
        );
    }
}

#[test]
fn a_claim_cannot_be_replayed_for_a_different_assignment_or_incomplete_population() {
    let (mut spec, mut sources, proposal, _) = fixture();
    let actual = spec.assignment;
    spec.assignment = pin("different-assignment");
    assert_eq!(
        spec.validate(&sources, proposal.clone(), Time(100))
            .unwrap_err(),
        QualificationError::StaleSelection
    );
    spec.assignment = actual;
    sources.complete = false;
    assert_eq!(
        spec.validate(&sources, proposal, Time(100)).unwrap_err(),
        QualificationError::StaleSelection
    );
}

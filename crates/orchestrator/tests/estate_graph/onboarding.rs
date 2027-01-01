// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::definitions::{DocumentRole, read_stream};
use bigip_orchestrator::estate::onboarding::{
    Check, Decision, FirstContact, IsolatedMember, ManagedChange, Management, Mode, Observed,
    OnboardingError, Plan, Reading, Requirement, Scope, Selected,
};

use super::{
    BTreeMap, BTreeSet, Candidate, Digest, Exposure, MemberIdentity, Population, Proposal,
    Qualified, Requirements, Slot, Time, digest, placement, source,
};

fn qualify(assignment: Digest, rebuilt: bool) -> Qualified {
    let mut selected = placement("ingress", "web").proposal().selected.clone();
    let edge = selected.get_mut("front").unwrap();
    edge.physical
        .retain(|member| member.name == edge.layout.writer);
    edge.layout
        .members
        .retain(|member| member == &edge.layout.writer);
    if rebuilt {
        let pair = selected.get_mut("web").unwrap();
        let old = pair.physical.pop_last().unwrap();
        pair.physical.insert(MemberIdentity {
            incarnation: "test-5".into(),
            ..old
        });
        pair.target_generation += 1;
    }
    let mut candidates = BTreeMap::new();
    let mut slots = BTreeMap::new();
    for (name, stamp) in &selected {
        let role = if name == "front" { "ingress" } else { "web" };
        candidates.insert(
            stamp.authority.clone(),
            Candidate {
                stamp: stamp.clone(),
                site: "east".into(),
                roles: [role.into()].into(),
                exposure: [Exposure::Public].into(),
                capabilities: BTreeSet::new(),
                available: BTreeMap::new(),
                valid_until: Time(20),
            },
        );
        slots.insert(
            name.clone(),
            Slot {
                site: "east".into(),
                role: role.into(),
                exposure: Exposure::Public,
                capabilities: BTreeSet::new(),
                min_members: 1,
                spread_group: None,
                capacity: BTreeMap::new(),
                source: source("/subjectScope"),
            },
        );
    }
    let population = digest("selected-platform-cohort");
    Requirements {
        application: "platform/application-delivery".into(),
        assignment,
        population,
        selection_epoch: 39,
        slots,
        paths: Vec::new(),
    }
    .validate(
        &Population {
            identity: population,
            complete: true,
            authorities: candidates,
            paths: BTreeMap::new(),
        },
        Proposal {
            assignment,
            population,
            selection_epoch: 39,
            selected,
        },
        Time(10),
    )
    .unwrap()
}

fn plan(mode: &str, rebuilt: bool, manage_external: bool) -> Plan {
    let [definition] = read_stream(
        "onboarding.yaml",
        include_str!("../../../../docs/design/estate-stdlib/examples/onboarding.yaml"),
        &[DocumentRole::Definition],
    )
    .unwrap()
    .try_into()
    .unwrap();
    let assignment_txt =
        include_str!("../../../../docs/design/estate-stdlib/examples/assignment.yaml")
            .split("\n---")
            .next()
            .unwrap()
            .replace("mode: verify", &format!("mode: {mode}"))
            .replace("roles: [web]", "roles: [web, ingress]");
    let [assignment] = read_stream(
        "assignment.yaml",
        &assignment_txt,
        &[DocumentRole::Assignment],
    )
    .unwrap()
    .try_into()
    .unwrap();
    let placement = qualify(assignment.digest(), rebuilt);
    let selected = placement
        .proposal()
        .selected
        .iter()
        .map(|(slot, authority)| {
            let management = if slot == "front" && !manage_external {
                Management::External
            } else {
                Management::Managed
            };
            let new_members = if slot == "web" && matches!(mode, "bootstrap" | "replace") {
                authority.physical.iter().rev().take(1).cloned().collect()
            } else {
                BTreeSet::new()
            };
            (
                slot.clone(),
                Selected {
                    management,
                    attachments: ["inside".into()].into(),
                    capabilities: ["tcp".into()].into(),
                    new_members,
                },
            )
        })
        .collect();
    Plan::expand(&definition, &assignment, &placement, &selected).unwrap()
}

fn evidence(plan: &Plan) -> (BTreeMap<Requirement, Digest>, Vec<Reading>) {
    let expected = plan
        .requirements()
        .iter()
        .map(|key| (key.clone(), digest("baseline-current")))
        .collect::<BTreeMap<_, _>>();
    let readings = expected
        .iter()
        .map(|(key, value)| Reading {
            requirement: key.clone(),
            material: Observed::Present(*value),
            evidence: digest("scoped-read"),
            complete: true,
            valid_until: Time(20),
        })
        .collect();
    (expected, readings)
}

fn drift(readings: &mut [Reading], member_name: &str) -> ManagedChange {
    let reading = readings.iter_mut().find(|reading| matches!(&reading.requirement.scope, Scope::Device { member, .. } if member.name == member_name)
        && reading.requirement.check == Check::Attachment("inside".into())).unwrap();
    let Observed::Present(after) = reading.material else {
        panic!("expected a current value");
    };
    reading.material = Observed::Absent;
    ManagedChange {
        requirement: reading.requirement.clone(),
        before: Observed::Absent,
        after,
        operation: digest("bigip-ensure-vlan"),
        ownership: digest("network-platform-owner"),
    }
}

#[test]
fn baseline_verifies_a_pair_and_never_grants_a_write_to_external_t3() {
    let verify = plan("verify", false, false);
    let (expected, mut readings) = evidence(&verify);
    assert!(verify.requirements().iter().any(
        |key| matches!(&key.scope, Scope::Group { members, .. } if members.len() == 2)
            && key.check == Check::Delivery
    ));
    assert_eq!(
        verify
            .requirements()
            .iter()
            .filter(|key| key.check == Check::PeerDelivery)
            .count(),
        2
    );
    assert_eq!(
        verify
            .requirements()
            .iter()
            .filter(|key| key.check == Check::Saved)
            .count(),
        3
    );
    let review = drift(&mut readings, "east-web-b");
    assert_eq!(verify.mode(), Mode::Verify);
    assert_eq!(
        verify
            .compare(&expected, &readings, &[review], &[], Time(12))
            .unwrap(),
        Decision::Drift(vec![
            readings
                .iter()
                .find(|reading| reading.material == Observed::Absent)
                .unwrap()
                .requirement
                .clone()
        ])
    );

    let converge = plan("converge", false, false);
    let (expected, mut readings) = evidence(&converge);
    let external = drift(&mut readings, "east-front-a");
    assert!(matches!(
        converge.compare(&expected, &readings, &[external], &[], Time(12)),
        Err(OnboardingError::Ownership)
    ));
    let (expected, mut readings) = evidence(&converge);
    let managed = drift(&mut readings, "east-web-b");
    assert_eq!(
        converge
            .compare(
                &expected,
                &readings,
                std::slice::from_ref(&managed),
                &[],
                Time(12)
            )
            .unwrap(),
        Decision::Change(Box::new(managed))
    );
}

#[test]
fn bootstrap_needs_external_access_and_replacement_invalidates_previous_proof() {
    let bootstrap = plan("bootstrap", false, false);
    let (expected, mut readings) = evidence(&bootstrap);
    let change = drift(&mut readings, "east-web-b");
    let Scope::Device {
        member, generation, ..
    } = &change.requirement.scope
    else {
        panic!("expected member-local change")
    };
    let contact = FirstContact {
        target: member.clone(),
        generation: *generation,
        route: digest("out-of-band"),
        trust: digest("pinned-first-contact"),
        valid_until: Time(20),
        replaced: None,
    };
    assert!(matches!(
        bootstrap.compare(
            &expected,
            &readings,
            std::slice::from_ref(&change),
            &[],
            Time(12)
        ),
        Err(OnboardingError::Access)
    ));
    assert_eq!(
        bootstrap
            .compare(
                &expected,
                &readings,
                std::slice::from_ref(&change),
                std::slice::from_ref(&contact),
                Time(12)
            )
            .unwrap(),
        Decision::Change(Box::new(change))
    );

    let replace = plan("replace", true, false);
    let (expected, mut replacement_readings) = evidence(&replace);
    let prior = &evidence(&bootstrap).1;
    assert!(
        matches!(replace.compare(&expected, prior, &[], &[], Time(12)).unwrap(), Decision::Observe(missing) if missing.iter().any(|key| key.check == Check::Identity))
    );
    let change = drift(&mut replacement_readings, "east-web-b");
    let Scope::Device {
        member, generation, ..
    } = &change.requirement.scope
    else {
        panic!("expected rebuilt member")
    };
    let mut replacement_contact = FirstContact {
        target: member.clone(),
        generation: *generation,
        ..contact.clone()
    };
    assert!(matches!(
        replace.compare(
            &expected,
            &replacement_readings,
            std::slice::from_ref(&change),
            std::slice::from_ref(&replacement_contact),
            Time(12)
        ),
        Err(OnboardingError::Access)
    ));
    replacement_contact.replaced = Some(IsolatedMember {
        previous: contact.target,
        previous_generation: contact.generation,
        isolation: digest("old-incarnation-fenced"),
    });
    assert_eq!(
        replace
            .compare(
                &expected,
                &replacement_readings,
                std::slice::from_ref(&change),
                &[replacement_contact],
                Time(12)
            )
            .unwrap(),
        Decision::Change(Box::new(change))
    );
}

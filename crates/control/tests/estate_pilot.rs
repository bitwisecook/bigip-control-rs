// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_control::{
    application::EstatePreview,
    estate::{
        Authority, AuthorityKind,
        consistency::{Cut, Desired, Expectation, Facet, Member, Reading, Unknown, Verdict},
        definitions::{Digest, DocumentRole, Location, Position, read_stream},
        graph::{Class, Declaration, Footprint, Pack, Program, Target, Unsupported},
        inventory::{Coverage, Time},
        qualification::{
            AuthorityStamp, Candidate, Exposure, MemberIdentity, Population, Proposal,
            Requirements, Slot,
        },
    },
};
use bigip_object::ObjectId;
use serde_json::json;

fn digest(value: &str) -> Digest {
    Digest::of("estate.test.pair", &value).unwrap()
}

fn location(path: &str) -> Location {
    Location {
        file: "shared.yaml".into(),
        document: 1,
        path: path.into(),
        position: Position {
            line: 12,
            column: 7,
        },
    }
}

struct ReadOnlyPack;

impl Pack for ReadOnlyPack {
    fn pin(&self) -> &'static str {
        "bigip-read-only-fixture@1"
    }

    fn footprint(
        &self,
        _: &Declaration,
        authority: Option<&AuthorityStamp>,
    ) -> Result<Footprint, Unsupported> {
        let authority = authority.ok_or_else(|| Unsupported {
            capability: "native observation".into(),
        })?;
        Ok(Footprint {
            representation: "asm/policy".into(),
            changes: [ObjectId::new(
                &authority.authority,
                "asm/policy",
                "/Common/shop-waf",
            )]
            .into(),
            references: BTreeSet::new(),
            conflicts: [authority.authority.clone()].into(),
            required_facets: [(Facet::Active, "policy".into())].into(),
        })
    }
}

fn selected_pair() -> bigip_control::estate::qualification::Qualified {
    let assignment = digest("release-shop-waf-pair@3");
    let population = digest("pair-inventory@17");
    let member = |suffix| MemberIdentity {
        name: format!("east-edge-{suffix}"),
        physical_id: format!("vm-{suffix}"),
        incarnation: "member#1".into(),
        failure_domain: format!("rack-{suffix}"),
    };
    let stamp = AuthorityStamp {
        authority: "east-edge".into(),
        target_generation: 19,
        writer_epoch: 7,
        layout: Authority {
            kind: AuthorityKind::Ltm,
            writer: "east-edge-a".into(),
            members: ["east-edge-a".into(), "east-edge-b".into()].into(),
        },
        physical: [member("a"), member("b")].into(),
    };
    let slot = Slot {
        site: "east".into(),
        role: "edge".into(),
        exposure: Exposure::Public,
        capabilities: ["waf.enforce".into()].into(),
        min_members: 2,
        spread_group: Some("pair".into()),
        capacity: BTreeMap::new(),
        source: location("/spec/roles/edge"),
    };
    let requirements = Requirements {
        application: "commerce/shop".into(),
        assignment,
        population,
        selection_epoch: 8,
        slots: BTreeMap::from([("pair".into(), slot)]),
        paths: Vec::new(),
    };
    requirements
        .validate(
            &Population {
                identity: population,
                complete: true,
                authorities: BTreeMap::from([(
                    "east-edge".into(),
                    Candidate {
                        stamp: stamp.clone(),
                        site: "east".into(),
                        roles: ["edge".into()].into(),
                        exposure: [Exposure::Public].into(),
                        capabilities: ["waf.enforce".into()].into(),
                        available: BTreeMap::new(),
                        valid_until: Time(20),
                    },
                )]),
                paths: BTreeMap::new(),
            },
            Proposal {
                assignment,
                population,
                selection_epoch: 8,
                selected: BTreeMap::from([("pair".into(), stamp)]),
            },
            Time(10),
        )
        .unwrap()
}

#[test]
fn preview_requires_both_physical_members_when_only_one_can_be_observed() {
    let definitions = read_stream(
        "shared.yaml",
        include_str!("../../../docs/design/estate-stdlib/examples/shared.yaml"),
        &[DocumentRole::Definition; 6],
    )
    .unwrap();
    let policy = &definitions[0];
    let placement = selected_pair();
    let program = Program {
        assignment: placement.proposal().assignment,
        incarnation: "release#1".into(),
        declarations: vec![Declaration {
            name: "shared-waf".into(),
            owner: policy.value()["owner"].as_str().unwrap().into(),
            component: "protection".into(),
            purpose: "verified-waf".into(),
            dimensions: BTreeMap::from([("site".into(), "east".into())]),
            target: Target::Device {
                slot: "pair".into(),
            },
            class: Class::Shared,
            outputs: BTreeMap::new(),
            inputs: BTreeMap::new(),
            dependencies: Vec::new(),
            source: location("/spec/settings"),
        }],
        relationships: Vec::new(),
        joins: Vec::new(),
        facts: BTreeMap::new(),
        shared_closure_resolved: true,
        source: location("/spec"),
    };
    let preview = EstatePreview::build(
        &program,
        &placement,
        Some(&ReadOnlyPack),
        [Expectation {
            unit: "shared-waf".into(),
            facet: Facet::Active,
            name: "policy".into(),
            field: "/enforcement".into(),
            wanted: Desired::Common(policy.value()["spec"]["settings"]["enforcement"].clone()),
            source_instance: "scoped-pair-inventory".into(),
            max_age_seconds: 10,
            source: location("/spec/settings/enforcement"),
        }],
        [],
    )
    .unwrap();

    let obligations: Vec<_> = preview.observations().cloned().collect();
    assert_eq!(
        obligations
            .iter()
            .map(|key| key.subject.member.clone())
            .collect::<Vec<_>>(),
        [
            Member::Physical {
                identity: "vm-a".into(),
                incarnation: "member#1".into()
            },
            Member::Physical {
                identity: "vm-b".into(),
                incarnation: "member#1".into()
            },
        ]
    );
    let cut = Cut {
        graph: preview.graph().digest(),
        accepted: program.assignment,
        fence: digest("cut-1"),
        opened: Time(10),
        closed: Time(12),
    };
    let reading = Reading {
        key: obligations[0].clone(),
        cut: cut.fence,
        source: "scoped-pair-inventory".into(),
        evidence: "opaque-peer-a".into(),
        observed: Time(11),
        current_until: Time(19),
        coverage: Coverage::Complete,
        value: json!({"enforcement": "blocking"}),
    };
    let report = preview.compare(cut, Time(12), &[reading]);
    assert_eq!(report.obligations()[&obligations[0]].result, Verdict::Match);
    assert_eq!(
        report.obligations()[&obligations[1]].result,
        Verdict::Unknown(Unknown::Missing)
    );
    assert!(!report.all_matched());
}

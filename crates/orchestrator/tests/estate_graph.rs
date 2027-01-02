// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{
    Authority, AuthorityKind,
    contracts::ValueType,
    definitions::{Digest, Location, Position},
    inventory::Time,
    placement::qualification::{
        AuthorityStamp, Candidate, Exposure, MemberIdentity, PathProof, Population, Proposal,
        Qualified, RequiredPath, Requirements, Slot,
    },
};
use bigip_object::ObjectId;
use bigip_orchestrator::estate::consistency::Facet;
use bigip_orchestrator::estate::graph::{
    Class, Declaration, Dependency, Fact, Footprint, Graph, GraphError, Join, Output, Pack,
    Program, Relationship, Target, Unsupported,
};

fn digest(value: &str) -> Digest {
    Digest::of("estate.test.input", &value).unwrap()
}

fn source(path: &str) -> Location {
    Location {
        file: "estate.yaml".into(),
        document: 1,
        path: path.into(),
        position: Position { line: 1, column: 1 },
    }
}

fn placement(ingress_role: &str, web_role: &str) -> Qualified {
    let assignment = digest("shop@7");
    let population = digest("east@17");
    let mut authorities = BTreeMap::new();
    let mut slots = BTreeMap::new();
    let mut selected = BTreeMap::new();
    for (name, role) in [("front", ingress_role), ("web", web_role)] {
        let member = format!("east-{name}-a");
        let peer = format!("east-{name}-b");
        let target = |member: &str| MemberIdentity {
            name: member.into(),
            physical_id: member.into(),
            incarnation: "test-4".into(),
            failure_domain: format!("rack-{member}"),
        };
        let stamp = AuthorityStamp {
            authority: format!("east-{name}"),
            target_generation: 19,
            writer_epoch: 7,
            physical: [target(&member), target(&peer)].into(),
            layout: Authority {
                kind: AuthorityKind::Ltm,
                writer: member.clone(),
                members: [member, peer].into(),
            },
        };
        authorities.insert(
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
            name.into(),
            Slot {
                site: "east".into(),
                role: role.into(),
                exposure: Exposure::Public,
                capabilities: BTreeSet::new(),
                min_members: 1,
                spread_group: None,
                capacity: BTreeMap::new(),
                source: source("/roles"),
            },
        );
        selected.insert(name.into(), stamp);
    }
    let (relationship, path) = fixture_path();
    let spec = Requirements {
        application: "commerce/shop".into(),
        assignment,
        population,
        selection_epoch: 30,
        slots,
        paths: vec![relationship],
    };
    spec.validate(
        &Population {
            identity: population,
            complete: true,
            authorities,
            paths: BTreeMap::from([(
                (path.from.clone(), path.to.clone(), path.purpose.clone()),
                path,
            )]),
        },
        Proposal {
            assignment,
            population,
            selection_epoch: 30,
            selected,
        },
        Time(10),
    )
    .unwrap()
}

fn fixture_path() -> (RequiredPath, PathProof) {
    let relationship = RequiredPath {
        from_slot: "front".into(),
        to_slot: "web".into(),
        purpose: "web-traffic".into(),
        source_space: "inside".into(),
        destination_space: "backend".into(),
        sources: ["192.0.2.1".parse().unwrap()].into(),
        forward: vec!["east-gateway".into()],
        return_hops: vec!["east-gateway".into()],
        source_instance: "fixture-inventory".into(),
        source: source("/paths/web"),
    };
    let path = PathProof {
        from: "east-front".into(),
        to: "east-web".into(),
        purpose: relationship.purpose.clone(),
        source_space: relationship.source_space.clone(),
        destination_space: relationship.destination_space.clone(),
        sources: relationship.sources.clone(),
        forward: relationship.forward.clone(),
        return_hops: relationship.return_hops.clone(),
        source_instance: relationship.source_instance.clone(),
        revision: "inventory@1".into(),
        attachment_generation: 19,
        expires: Time(20),
    };
    (relationship, path)
}

fn unit(name: &str, class: Class, target: Target) -> Declaration {
    Declaration {
        name: name.into(),
        owner: if class == Class::Shared {
            "platform"
        } else {
            "commerce"
        }
        .into(),
        component: name.into(),
        purpose: "fixture".into(),
        dimensions: BTreeMap::from([("site".into(), "east".into())]),
        target,
        class,
        outputs: BTreeMap::new(),
        inputs: BTreeMap::new(),
        dependencies: Vec::new(),
        source: source(&format!("/spec/components/{name}")),
    }
}

fn native(slot: &str) -> Target {
    Target::Device { slot: slot.into() }
}

fn fixture() -> Program {
    let shared = unit("waf", Class::Shared, native("web"));
    let mut web = unit("web", Class::Service, native("web"));
    let mut front = unit("ingress", Class::Ingress, native("front"));
    web.outputs.insert(
        "socket".into(),
        Output {
            kind: ValueType::Text,
            required: true,
        },
    );
    front.inputs.insert("backend".into(), ValueType::Text);
    front.dependencies.push((
        Dependency::Consumes {
            producer: "web".into(),
            output: "socket".into(),
            field: "backend".into(),
        },
        source("/spec/components/ingress/backend"),
    ));
    let mut dns = unit(
        "dns",
        Class::Publication,
        Target::Provider {
            authority: "external-dns".into(),
            generation: 1,
            epoch: 5,
            binding: digest("dns-binding@1"),
        },
    );
    dns.dependencies
        .push((success("ingress"), source("/spec/publication")));
    Program {
        assignment: digest("shop@7"),
        incarnation: "fixture-shop#1".into(),
        declarations: vec![dns, front, web, shared],
        relationships: vec![Relationship {
            consumer: "ingress".into(),
            producer: "web".into(),
            purpose: "web-traffic".into(),
            source: source("/paths/web"),
        }],
        joins: vec![Join {
            consumer: "ingress".into(),
            members: ["web".into()].into(),
            relationship: digest("ring-east"),
            complete: true,
            allowed_empty: None,
            source: source("/dependencies/join"),
        }],
        shared_closure_resolved: true,
        source: source("/spec"),
        facts: BTreeMap::from([(
            "vendor-profile".into(),
            Fact {
                predicate: digest("http-profile@2"),
                object: Some(ObjectId::new(
                    "east-web",
                    "ltm/profile/http",
                    "/Common/http",
                )),
            },
        )]),
    }
}

fn success(producer: &str) -> Dependency {
    Dependency::RequiresSuccess {
        producer: producer.into(),
    }
}

struct FixturePack;

impl Pack for FixturePack {
    fn pin(&self) -> &'static str {
        "bigip-test@2"
    }

    fn footprint(
        &self,
        unit: &Declaration,
        authority: Option<&AuthorityStamp>,
    ) -> Result<Footprint, Unsupported> {
        let mut footprint = Footprint {
            material: digest(&unit.name),
            representation: "native-fixture@1".into(),
            changes: BTreeSet::new(),
            references: BTreeSet::new(),
            tenants: BTreeSet::new(),
            conflicts: BTreeSet::new(),
            required_facets: [(Facet::Running, "configuration".into())].into(),
        };
        if let Some(authority) = authority {
            let path = format!("/Commerce/{}", unit.name);
            let kind = if unit.class == Class::Shared {
                "asm/policy"
            } else {
                "ltm/virtual"
            };
            footprint
                .changes
                .insert(ObjectId::new(&authority.authority, kind, &path));
            footprint.conflicts.insert(authority.authority.clone());
            if unit.name == "web" {
                footprint.references.insert(ObjectId::new(
                    "east-web",
                    "asm/policy",
                    "/Commerce/waf",
                ));
                footprint.references.insert(ObjectId::new(
                    "east-web",
                    "ltm/profile/http",
                    "/Common/http",
                ));
            }
        }
        Ok(footprint)
    }
}

#[test]
fn graph_derives_material_fact_and_shared_edges_independently_of_roles_and_input_order() {
    let mut program = fixture();
    let graph =
        Graph::compile(&program, &placement("tier-1", "tier-2"), Some(&FixturePack)).unwrap();
    assert_eq!(graph.order(), &["waf", "web", "ingress", "dns"]);
    assert_eq!(
        graph.units()["web"]
            .dependencies
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        [
            success("waf"),
            Dependency::RequiresFact {
                fact: "vendor-profile".into()
            },
        ]
        .into()
    );
    assert_eq!(
        graph.units()["ingress"]
            .dependencies
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        [
            success("waf"),
            success("web"),
            Dependency::Consumes {
                producer: "web".into(),
                output: "socket".into(),
                field: "backend".into()
            },
        ]
        .into()
    );
    assert_eq!(
        graph.units()["dns"]
            .dependencies
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        [success("waf"), success("ingress"),].into()
    );
    program.declarations.reverse();
    let reordered =
        Graph::compile(&program, &placement("client", "origin"), Some(&FixturePack)).unwrap();
    assert_eq!(reordered.order(), graph.order());
    assert_eq!(reordered.digest(), graph.digest());
}

#[test]
fn graph_refuses_absent_pack_and_unproved_relationships() {
    let mut program = fixture();
    let placement = placement("edge", "web");
    assert!(matches!(
        Graph::compile(&program, &placement, None),
        Err(GraphError::Unresolved { at, reason: "device pack is not registered" }) if at.path == "/spec"
    ));
    program.relationships[0].purpose = "unrelated".into();
    assert!(matches!(
        Graph::compile(&program, &placement, Some(&FixturePack)),
        Err(GraphError::Unresolved { at, reason: "deployment relationship is unresolved" }) if at.path == "/paths/web"
    ));
}

#[test]
fn an_unproved_shared_closure_or_join_cannot_fall_back_to_empty() {
    let mut program = fixture();
    let placement = placement("edge", "web");
    program.shared_closure_resolved = false;
    assert!(matches!(
        Graph::compile(&program, &placement, Some(&FixturePack)),
        Err(GraphError::Unresolved {
            reason: "required shared closure is unresolved",
            ..
        })
    ));
    program.shared_closure_resolved = true;
    program.joins[0].members.clear();
    assert!(matches!(
        Graph::compile(&program, &placement, Some(&FixturePack)),
        Err(GraphError::Unresolved { at, reason: "required deployment join is unresolved" }) if at.path == "/dependencies/join"
    ));
}

#[test]
fn native_references_cannot_be_removed_by_omitting_a_dependency() {
    let mut program = fixture();
    let placement = placement("edge", "web");
    program.facts.clear();
    assert!(matches!(
        Graph::compile(&program, &placement, Some(&FixturePack)),
        Err(GraphError::Unresolved { at, reason: "native reference lacks a producer or scoped fact" })
            if at.path == "/spec/components/web"
    ));
}

#[test]
fn cycle_points_to_the_edges_and_material_type_errors_point_to_the_field() {
    let mut program = fixture();
    let placement = placement("edge", "web");
    let web = program
        .declarations
        .iter_mut()
        .find(|unit| unit.name == "web")
        .unwrap();
    web.dependencies
        .push((success("ingress"), source("/spec/components/web/cyclic")));
    let cycle = Graph::compile(&program, &placement, Some(&FixturePack)).unwrap_err();
    assert!(
        matches!(cycle, GraphError::Cycle { path } if path.iter().any(|(_, edge)| edge.path == "/spec/components/web/cyclic"))
    );

    let mut program = fixture();
    let web = program
        .declarations
        .iter_mut()
        .find(|unit| unit.name == "web")
        .unwrap();
    web.outputs.get_mut("socket").unwrap().kind = ValueType::Boolean;
    assert!(matches!(
        Graph::compile(&program, &placement, Some(&FixturePack)),
        Err(GraphError::Unresolved { at, reason: "material dependency has no compatible producer output" })
            if at.path == "/spec/components/ingress/backend"
    ));
}

use bigip_estate::inventory::Coverage;
use bigip_orchestrator::estate::consistency::{
    Contract, Cut, Desired, Expectation, FieldRef, Member, Reading, Relation, Unknown, Verdict,
};
use serde_json::json;

fn member(name: &str) -> Member {
    Member::Physical {
        identity: name.into(),
        incarnation: "test-4".into(),
    }
}

fn consistency_fixture(per_member: bool, relation: bool) -> (Contract, Cut, Vec<Reading>) {
    let graph =
        Graph::compile(&fixture(), &placement("public", "web"), Some(&FixturePack)).unwrap();
    let facets = ["waf", "web", "ingress", "dns"].into_iter().map(|unit| {
        let wanted = if per_member && unit == "web" {
            Desired::PerMember(BTreeMap::from([
                ("east-web-a".into(), json!("origin-a")),
                ("east-web-b".into(), json!("origin-b")),
            ]))
        } else {
            Desired::Common(json!("blocking"))
        };
        Expectation {
            unit: unit.into(),
            facet: Facet::Running,
            name: "configuration".into(),
            field: "/mode".into(),
            wanted,
            source_instance: "fixture-reading".into(),
            max_age_seconds: 10,
            source: source("/comparison/mode"),
        }
    });
    let field = |unit: &str, name| FieldRef {
        unit: unit.into(),
        member: member(name),
        facet: Facet::Running,
        expectation: "configuration".into(),
        path: "/socket".into(),
    };
    let relations = relation.then(|| Relation {
        name: "ingress-handoff".into(),
        left: field("ingress", "east-front-a"),
        right: field("web", "east-web-a"),
        source: source("/comparison/handoff"),
    });
    let contract = Contract::freeze(&graph, facets, relations).unwrap();
    let cut = Cut {
        graph: graph.digest(),
        accepted: digest("shop@7"),
        fence: digest("fixture-cut-31"),
        opened: Time(12),
        closed: Time(14),
    };
    let readings = contract
        .obligations()
        .map(|key| {
            let mode = if per_member && key.unit == "web" {
                if key.subject.member == member("east-web-a") {
                    "origin-a"
                } else {
                    "origin-b"
                }
            } else {
                "blocking"
            };
            Reading {
                key: key.clone(),
                cut: cut.fence,
                source: "fixture-reading".into(),
                evidence: "report-ref".into(),
                observed: Time(13),
                current_until: Time(20),
                coverage: Coverage::Complete,
                value: json!({"mode": mode, "socket": "192.0.2.21:8443"}),
            }
        })
        .collect();
    (contract, cut, readings)
}

#[test]
fn agreement_between_wrong_peers_does_not_match_intent() {
    let (contract, cut, mut readings) = consistency_fixture(false, false);
    assert_eq!(readings.len(), 7);
    assert!(
        contract
            .compare(cut.clone(), Time(14), &readings)
            .all_matched()
    );
    for reading in &mut readings {
        if reading.key.unit == "web" {
            reading.value["mode"] = json!("transparent");
        }
    }
    let report = contract.compare(cut, Time(14), &readings);
    let web: Vec<_> = report
        .obligations()
        .iter()
        .filter(|(key, _)| key.unit == "web")
        .map(|(key, result)| (key.subject.member.clone(), result.result))
        .collect();
    assert_eq!(
        web,
        vec![
            (member("east-web-a"), Verdict::Mismatch),
            (member("east-web-b"), Verdict::Mismatch)
        ]
    );
    assert!(!report.all_matched());
}

#[test]
fn missing_peer_and_mismatched_peer_remain_separate_obligations() {
    let (contract, cut, mut readings) = consistency_fixture(false, false);
    readings.retain(|reading| {
        reading.key.unit != "web" || reading.key.subject.member == member("east-web-a")
    });
    readings
        .iter_mut()
        .find(|reading| reading.key.unit == "web")
        .unwrap()
        .value["mode"] = json!("transparent");
    let report = contract.compare(cut, Time(14), &readings);
    let web: Vec<_> = report
        .obligations()
        .iter()
        .filter(|(key, _)| key.unit == "web")
        .map(|(key, result)| (key.subject.member.clone(), result.result))
        .collect();
    assert_eq!(
        web,
        vec![
            (member("east-web-a"), Verdict::Mismatch),
            (member("east-web-b"), Verdict::Unknown(Unknown::Missing))
        ]
    );
    assert!(!report.all_matched());
}

#[test]
fn declared_per_member_values_match_but_undeclared_variations_fail() {
    let (contract, cut, mut readings) = consistency_fixture(true, false);
    assert!(
        contract
            .compare(cut.clone(), Time(14), &readings)
            .all_matched()
    );
    readings
        .iter_mut()
        .find(|reading| {
            reading.key.unit == "web" && reading.key.subject.member == member("east-web-b")
        })
        .unwrap()
        .value["mode"] = json!("origin-c");
    assert!(!contract.compare(cut, Time(14), &readings).all_matched());
}

#[test]
fn consistent_local_facets_cannot_hide_a_wrong_site_handoff() {
    let (contract, cut, mut readings) = consistency_fixture(false, true);
    assert!(
        contract
            .compare(cut.clone(), Time(14), &readings)
            .all_matched()
    );
    readings
        .iter_mut()
        .find(|reading| {
            reading.key.unit == "ingress" && reading.key.subject.member == member("east-front-a")
        })
        .unwrap()
        .value["socket"] = json!("198.51.100.35:8443");
    let report = contract.compare(cut, Time(14), &readings);
    assert!(
        report
            .obligations()
            .values()
            .all(|finding| finding.result == Verdict::Match)
    );
    assert_eq!(
        report.relations()["ingress-handoff"].result,
        Verdict::Mismatch
    );
    assert!(!report.all_matched());
}

#[path = "estate_graph/session.rs"]
mod session;

#[path = "estate_graph/onboarding.rs"]
mod onboarding;

#[path = "estate_graph/topology.rs"]
mod topology;

#[path = "estate_graph/egress.rs"]
mod egress;

#[path = "estate_graph/recovery.rs"]
mod recovery;

#[path = "estate_graph/impact.rs"]
mod impact;

#[path = "estate_graph/continuity.rs"]
mod continuity;

#[path = "estate_graph/engine.rs"]
mod engine;

#[test]
fn a_later_native_writer_consumes_the_converged_revision_before_revising_an_object() {
    struct TransitionPack;
    impl Pack for TransitionPack {
        fn pin(&self) -> &'static str {
            "native-transition-test@1"
        }

        fn footprint(
            &self,
            declaration: &Declaration,
            authority: Option<&AuthorityStamp>,
        ) -> Result<Footprint, Unsupported> {
            let mut footprint = FixturePack.footprint(declaration, authority)?;
            let object = ObjectId::new("east-web", "ltm/virtual", "/Commerce/shop");
            if declaration.class == Class::Stage {
                footprint.changes = [object].into();
            } else if declaration.class == Class::Converge {
                footprint.changes = [ObjectId::new(
                    "east-web",
                    "cm/device-group",
                    "/Common/proof",
                )]
                .into();
                footprint.references.insert(object);
            } else if declaration.name == "consumer" {
                footprint.references.insert(object);
            }
            Ok(footprint)
        }
    }

    let output = || Output {
        kind: ValueType::Text,
        required: true,
    };
    let mut prepare = unit("prepare", Class::Stage, native("web"));
    prepare.outputs.insert("pending".into(), output());
    let mut activate = unit("activate", Class::Stage, native("web"));
    activate.outputs.insert("pending".into(), output());
    activate
        .inputs
        .insert("predecessor".into(), ValueType::Text);
    activate.dependencies.push((
        Dependency::Consumes {
            producer: "sync-prepared".into(),
            output: "converged".into(),
            field: "predecessor".into(),
        },
        source("/activate/predecessor"),
    ));
    let convergence = |name, producer: &str| {
        let mut step = unit(name, Class::Converge, native("web"));
        step.inputs.insert("pending".into(), ValueType::Text);
        step.outputs.insert("converged".into(), output());
        step.dependencies.push((
            Dependency::Consumes {
                producer: producer.into(),
                output: "pending".into(),
                field: "pending".into(),
            },
            source("/sync/pending"),
        ));
        step
    };
    let mut program = fixture();
    program.relationships.clear();
    program.joins.clear();
    program.facts.clear();
    program.declarations = vec![
        unit("consumer", Class::Service, native("web")),
        convergence("sync-active", "activate"),
        activate,
        convergence("sync-prepared", "prepare"),
        prepare,
    ];
    let placement = placement("edge", "service");
    let graph = Graph::compile(&program, &placement, Some(&TransitionPack)).unwrap();
    assert_eq!(
        graph.order(),
        [
            "prepare",
            "sync-prepared",
            "activate",
            "sync-active",
            "consumer"
        ]
    );
    assert!(
        graph.units()["consumer"]
            .dependencies
            .contains_key(&success("sync-active"))
    );

    let activation = &mut program.declarations[2];
    activation.inputs.clear();
    activation.dependencies = vec![(success("sync-prepared"), source("/activate/predecessor"))];
    let error = Graph::compile(&program, &placement, Some(&TransitionPack)).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("multiple units write the same native object")
    );
}

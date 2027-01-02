// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_control::{
    Edit,
    application::{
        EstatePreview,
        native::{
            DirectHttpsBindings, DirectHttpsStageAction, NativeStage, NativeStageInput,
            direct_https_document, direct_https_stages,
        },
    },
    estate::{
        Authority, AuthorityKind, Placement, Unit,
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
            material: digest("shop-waf-r12"),
            changes: [ObjectId::new(
                &authority.authority,
                "asm/policy",
                "/Common/shop-waf",
            )]
            .into(),
            references: BTreeSet::new(),
            tenants: BTreeSet::new(),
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

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "compares staged and combined lowering with one placement witness"
)]
fn shop_one_lowers_through_sdk_placement_and_owns_only_its_native_edits() {
    let definitions = read_stream(
        "workloads.yaml",
        include_str!("../../../docs/design/estate-stdlib/examples/workloads.yaml"),
        &[DocumentRole::Definition; 3],
    )
    .unwrap();
    let shop = &definitions[0];
    let mut bindings = DirectHttpsBindings {
        role: "edge",
        virtual_name: "/Commerce/shop-listener",
        monitor_name: "/Commerce/shop-ready",
        pool_name: "/Commerce/shop-origin",
        client_ssl_name: "/Commerce/shop-tls",
        routing_policy_name: "/Commerce/shop-protect",
        http_profile: "/Common/platform-http-four",
        waf_policy: "/Common/shop-waf",
        certificate: "/Commerce/shop-r8.crt",
        private_key: "/Commerce/shop-r8.key",
        tls_parent: "/Common/clientssl",
        tls_cipher_group: "/Common/web-approved",
        tls_options: "no-tlsv1 no-tlsv1.1",
        address: "203.0.113.40".parse().unwrap(),
    };
    let selected = selected_pair();
    let stamp = &selected.proposal().selected["pair"];
    let placement = Placement {
        application: "commerce/shop".into(),
        roles: BTreeMap::from([(
            "edge".into(),
            vec![Unit {
                name: "east-pair".into(),
                devices: stamp.layout.members.iter().cloned().collect(),
                folder: Some("/Commerce".into()),
                ..Unit::default()
            }],
        )]),
        authorities: BTreeMap::from([(stamp.authority.clone(), stamp.layout.clone())]),
        ..Placement::default()
    };
    let authorities = BTreeMap::from([(
        "edge".into(),
        BTreeMap::from([("east-pair".into(), stamp.authority.clone())]),
    )]);
    let compile = |bindings: &DirectHttpsBindings<'_>| {
        let (document, supplies) = direct_https_document(shop, bindings).unwrap();
        assert_eq!(supplies.len(), 1);
        assert!(
            supplies["listener-destination"]
                .as_str()
                .unwrap()
                .ends_with(":443")
        );
        NativeStage::compile(&NativeStageInput {
            name: "shop-pair",
            slot: "pair",
            document: &document,
            definition: shop.digest(),
            supplies: &supplies,
            placement: &placement,
            qualified: &selected,
            authorities: &authorities,
        })
        .unwrap()
    };
    let stage = compile(&bindings);
    let declaration = Declaration {
        name: "shop-pair".into(),
        owner: "commerce".into(),
        component: "web".into(),
        purpose: "https".into(),
        dimensions: BTreeMap::new(),
        target: Target::Device {
            slot: "pair".into(),
        },
        class: Class::Service,
        outputs: BTreeMap::new(),
        inputs: BTreeMap::new(),
        dependencies: Vec::new(),
        source: shop.location("/spec/listeners/web").unwrap(),
    };
    let footprint = stage.footprint(&declaration, Some(stamp)).unwrap();
    assert_shop_footprint(&stage, &footprint, stamp, &bindings);
    let mut phases = BTreeMap::new();
    let staged_sources = direct_https_stages(shop, &bindings).unwrap();
    let actions: BTreeMap<_, _> = staged_sources
        .iter()
        .map(|stage| (stage.unit_name.as_str(), stage.action))
        .collect();
    assert_eq!(actions["routing-draft"], DirectHttpsStageAction::Prepare);
    assert_eq!(
        actions["routing"],
        DirectHttpsStageAction::PublishRouting {
            draft: "routing-draft"
        }
    );
    assert_eq!(
        actions["listener-enable"],
        DirectHttpsStageAction::EnableListener {
            disabled: "listener"
        }
    );
    for phase in staged_sources {
        let staged = NativeStage::compile(&NativeStageInput {
            name: &phase.unit_name,
            slot: "pair",
            document: &phase.document,
            definition: shop.digest(),
            supplies: &phase.supplies,
            placement: &placement,
            qualified: &selected,
            authorities: &authorities,
        })
        .unwrap();
        let mut unit = declaration.clone();
        unit.name = phase.unit_name.clone();
        phases.insert(
            phase.unit_name,
            staged.footprint(&unit, Some(stamp)).unwrap(),
        );
    }
    assert_staged_shop_footprint(&phases, &footprint, stamp, &bindings);
    bindings.address = "203.0.113.41".parse().unwrap();
    let changed = compile(&bindings)
        .footprint(&declaration, Some(stamp))
        .unwrap();
    assert_eq!(footprint.changes, changed.changes);
    assert_ne!(footprint.material, changed.material);
    let mut foreign = declaration;
    foreign.owner = "platform".into();
    assert!(stage.footprint(&foreign, Some(stamp)).is_err());
}

fn assert_staged_shop_footprint(
    phases: &BTreeMap<String, Footprint>,
    combined: &Footprint,
    stamp: &AuthorityStamp,
    bindings: &DirectHttpsBindings<'_>,
) {
    let mut changes = BTreeSet::new();
    let mut revised = BTreeSet::new();
    let mut references = BTreeSet::new();
    for phase in phases.values() {
        for object in &phase.changes {
            if !changes.insert(object.clone()) {
                revised.insert(object.clone());
            }
        }
        references.extend(phase.references.iter().cloned());
    }
    references.retain(|object| !changes.contains(object));
    let listener = ObjectId::new(&stamp.authority, "ltm/virtual", bindings.virtual_name);
    assert_eq!(revised, [listener.clone()].into());
    assert_eq!(phases["listener-enable"].changes, [listener].into());
    let (partition, name) = bindings.routing_policy_name.rsplit_once('/').unwrap();
    let draft = ObjectId::new(
        &stamp.authority,
        "ltm/policy",
        &format!("{partition}/Drafts/{name}"),
    );
    assert!(phases["routing-draft"].changes.contains(&draft));
    assert_eq!(
        changes
            .difference(&combined.changes)
            .cloned()
            .collect::<BTreeSet<_>>(),
        phases["routing-draft"].changes
    );
    assert!(combined.changes.is_subset(&changes));
    assert_eq!(references, combined.references);
    for (unit, native) in [
        (
            "origin-192-0-2-21",
            "/Commerce/origin-shop-origin-192-0-2-21",
        ),
        (
            "origin-192-0-2-22",
            "/Commerce/origin-shop-origin-192-0-2-22",
        ),
    ] {
        let node = ObjectId::new(&stamp.authority, "ltm/node", native);
        assert!(phases[unit].changes.contains(&node));
        assert!(phases["pool"].references.contains(&node));
    }
    for (consumer, kind, object) in [
        ("pool", "ltm/monitor/http", bindings.monitor_name),
        ("listener", "ltm/pool", bindings.pool_name),
        ("listener", "ltm/policy", bindings.routing_policy_name),
        (
            "listener",
            "ltm/profile/web-security",
            "/Common/websecurity",
        ),
        ("listener", "ltm/profile/tcp", "/Common/tcp"),
        ("routing-draft", "asm/policy", bindings.waf_policy),
        ("routing", "asm/policy", bindings.waf_policy),
        (
            "listener",
            "ltm/profile/client-ssl",
            bindings.client_ssl_name,
        ),
    ] {
        assert!(phases[consumer].references.contains(&ObjectId::new(
            &stamp.authority,
            kind,
            object
        )));
    }
}

fn assert_shop_footprint(
    stage: &NativeStage,
    footprint: &Footprint,
    stamp: &AuthorityStamp,
    bindings: &DirectHttpsBindings<'_>,
) {
    for (kind, name) in [
        ("ltm/monitor/http", bindings.monitor_name),
        ("ltm/pool", bindings.pool_name),
        ("ltm/profile/client-ssl", bindings.client_ssl_name),
        ("ltm/policy", bindings.routing_policy_name),
        ("ltm/virtual", bindings.virtual_name),
    ] {
        assert!(
            footprint
                .changes
                .contains(&ObjectId::new(&stamp.authority, kind, name)),
            "{kind}"
        );
    }
    assert!(
        footprint
            .changes
            .iter()
            .any(|entry| entry.is("ltm/policy/rules") && entry.name() == "protect")
    );
    assert_eq!(
        footprint
            .changes
            .iter()
            .filter(|entry| entry.is("ltm/pool/members"))
            .count(),
        2
    );
    for edit in stage
        .workload()
        .edits()
        .iter()
        .filter(|edit| edit.key().kind.path() == "ltm/pool/members")
    {
        assert!(
            matches!(edit, bigip_planner::Edit::Converge { desired, .. } if !desired.contains_key("address"))
        );
    }
    for (kind, name) in [
        ("asm/policy", bindings.waf_policy),
        ("ltm/profile/http", bindings.http_profile),
    ] {
        let shared = ObjectId::new(&stamp.authority, kind, name);
        assert!(footprint.references.contains(&shared));
        assert!(!footprint.changes.contains(&shared));
    }
    assert!(
        footprint
            .required_facets
            .contains(&(Facet::Saved, "configuration".into()))
    );
    assert!(
        footprint
            .required_facets
            .contains(&(Facet::Active, "effective-attachment".into()))
    );
    assert!(stage.workload().edits().iter().any(|edit| matches!(
        edit,
        Edit::Converge { key, desired, .. } if key.kind.path() == "ltm/virtual"
            && desired.get("enabled") == Some(&bigip_planner::Desired::Value(bigip_control::Value::Flag(false)))
    )));
    assert!(stage.workload().edits().iter().any(|edit| matches!(
        edit,
        Edit::Converge { key, desired, .. } if key.kind.path() == "ltm/profile/client-ssl"
            && desired.get("options") == Some(&bigip_planner::Desired::Value(
                bigip_control::Value::from("{ no-tlsv1 no-tlsv1.1 }")
            ))
    )));
    let edits = stage.workload().edits();
    let policy = edits
        .iter()
        .position(|edit| {
            matches!(
                edit,
                Edit::Converge { key, .. } if key.kind.path() == "ltm/policy"
            )
        })
        .unwrap();
    let rule = edits
        .iter()
        .position(|edit| edit.key().kind.path() == "ltm/policy/rules")
        .unwrap();
    assert!(policy < rule);
    assert!(stage.workload().edits().iter().any(|edit| matches!(
        edit,
        Edit::Ensure { key, fields } if key.kind.path() == "ltm/policy/rules"
            && fields["actions"].to_string().contains("asm enable policy /Common/shop-waf")
    )));
}

#[path = "estate_pilot/native_session.rs"]
mod native_session;

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod unproven;

use bigip_control::application::native::{
    Artefacts, Document, Origin, Pack, Packs, Placement, PlacementAuthorities, Workload,
    authority_order, compile, compile_estate, compile_for_placement,
};
use bigip_control::blocking::{Adaptor, Device, Estate, Providers, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Adoption, Call, Change, Class, Edit, ObjectRef, Value, pool};
use bigip_transport_fixture::Device as Fixture;

const PLACED: &str = r"
version: 1
application: checkout
owner: payments
components:
  listener:
    kind: ltm/virtual
    role: edge
    name: /P/listener
    uses:
      default-pool: service
  service:
    kind: ltm/pool
    role: edge
    name: /P/backend
    spec:
      load-balancing-mode: ratio-member
  shared:
    kind: ltm/pool
    name: /P/shared
    management: borrowed
";

const POOL_WORKLOAD: &str = r"
version: 1
application: checkout
owner: payments
components:
  service:
    kind: ltm/pool
    role: edge
    name: /P/backend
    spec:
      load-balancing-mode: ratio-member
  shared:
    kind: ltm/pool
    name: /P/shared
    management: borrowed
";

const DIMENSIONED: &str = r"
version: 1
application: checkout
owner: payments
dimensions:
  site: {values: [east, west]}
  cohort: {values: [green, blue]}
components:
  listener:
    kind: ltm/virtual
    role: edge
    for_each: [site]
    name: /P/listener-{site}
    spec:
      default-pool: {ref: service}
    uses:
      rules: [edge-rule, common-rule]
  service:
    kind: ltm/pool
    role: edge
    for_each: [site]
    name: /P/backend-{site}
    spec:
      description: {dimension: site}
  edge-rule:
    kind: ltm/rule
    management: borrowed
    for_each: [site, cohort]
    name: /P/rule-{site}-{cohort}
  common-rule:
    kind: ltm/rule
    management: borrowed
    name: /P/rule-common
";

const DISTRIBUTED: &str = r"
version: 1
application: checkout
owner: payments
components:
  primary:
    kind: ltm/pool
    role: east
    name: /P/checkout
    spec:
      load-balancing-mode: ratio-member
  secondary:
    kind: ltm/pool
    role: west
    name: /P/checkout
    spec:
      load-balancing-mode: least-connections-member
";

fn estate_placement() -> Placement {
    [
        ("east".into(), "east-a".into()),
        ("west".into(), "west-a".into()),
    ]
    .into()
}

fn estate_adaptor(east: &Fixture, west: &Fixture, providers: Providers) -> Adaptor {
    Adaptor::open(
        [
            (
                "east-a",
                RestDriver::new(Connection::exchange(east.clone())),
            ),
            (
                "west-a",
                RestDriver::new(Connection::exchange(west.clone())),
            ),
        ],
        providers,
    )
    .unwrap()
}

fn placement() -> Placement {
    [("edge".into(), "east-a".into())].into()
}

fn workload(text: &str) -> Workload {
    compile(&Document::parse(text).unwrap(), "east-a", &placement()).unwrap()
}

fn fixture() -> (Device, Fixture) {
    fixture_with(Providers::in_memory())
}

fn fixture_with(providers: Providers) -> (Device, Fixture) {
    let fixture = Fixture::with_pool("/P/shared", &[]);
    let adaptor = Adaptor::open(
        [
            (
                "east-a",
                RestDriver::new(Connection::exchange(fixture.clone())),
            ),
            (
                "west-a",
                RestDriver::new(Connection::exchange(Fixture::with_pool("/P/shared", &[]))),
            ),
        ],
        providers,
    )
    .unwrap();
    (adaptor.device("east-a").unwrap(), fixture)
}

fn claim(owner: &str) -> Adoption {
    Adoption {
        owner: owner.into(),
        managed: vec![],
        actor: "engineer".into(),
        approval: "fixture".into(),
    }
}

#[test]
fn document_resolves_catalogue_links_and_orders_the_dependencies() {
    let selected = workload(PLACED);
    assert_eq!(selected.authority(), "east-a");
    assert_eq!(selected.application(), "checkout");
    assert_eq!(selected.owner(), "payments");
    let resources = selected.resources();
    assert_eq!(resources[0].component, "service");
    assert_eq!(resources[1].component, "listener");
    assert_eq!(resources[1].requires, ["service"]);
    assert_eq!(resources[1].role.as_deref(), Some("edge"));
    assert!(!resources[2].managed);
    assert!(
        matches!(&selected.edits()[2], Edit::RequirePresent { key } if *key == pool("/P/shared"))
    );
    let Edit::Converge { desired, .. } = &selected.edits()[1] else {
        panic!("expected a managed component");
    };
    assert_eq!(
        desired["default-pool"],
        bigip_control::Desired::Value("/P/backend".into())
    );
}

#[test]
fn document_rejects_wrong_slots_and_placement_and_baseline_writes() {
    let doc = Document::parse(PLACED).unwrap();
    assert!(compile(&doc, "west-a", &placement()).is_err());
    let bad_slot = PLACED.replace("default-pool: service", "default-pool: listener");
    assert!(compile(&Document::parse(&bad_slot).unwrap(), "east-a", &placement()).is_err());
    for kind in [
        "net/vlan",
        "net/vlan/interfaces",
        "sys/network-object",
        "sys/license/step",
        "cm/device-trust",
        "sys/ntp",
        "sys/software/image",
    ] {
        let baseline = POOL_WORKLOAD.replace("ltm/pool", kind);
        let problem =
            compile(&Document::parse(&baseline).unwrap(), "east-a", &placement()).unwrap_err();
        assert!(problem.message.contains("must borrow"), "{kind}: {problem}");
    }
}

#[test]
fn a_list_in_spec_takes_components_and_full_paths() {
    let document = r"
version: 1
application: checkout
owner: payments
components:
  listener:
    kind: ltm/virtual
    role: edge
    name: /P/listener
    spec: {rules: [/Common/_sys_https_redirect, {ref: redirect}, /P/last]}
  redirect: {kind: ltm/rule, role: edge, name: /P/redirect, spec: {code: 'when HTTP_REQUEST {}'}}
  last: {kind: ltm/rule, role: edge, name: /P/last, spec: {code: 'when HTTP_REQUEST {}'}}
  egress: {kind: ltm/snatpool, role: edge, name: /P/egress, spec: {members: [192.0.2.9, /P/192.0.2.8]}}
";
    let plan = workload(document);
    let value = |name: &str, field: &str| {
        let mut edits = plan.edits().iter();
        edits
            .find_map(|edit| match edit {
                Edit::Converge { key, desired, .. } if key.name.as_deref() == Some(name) => {
                    desired.get(field).cloned()
                }
                _ => None,
            })
            .unwrap()
    };
    let list = |names: &[&str]| {
        let names = names.iter().map(|&name| Value::from(name)).collect();
        bigip_control::Desired::Value(Value::List(names))
    };
    assert_eq!(
        value("/P/listener", "rules"),
        list(&["/Common/_sys_https_redirect", "/P/redirect", "/P/last"])
    );
    assert_eq!(
        value("/P/egress", "members"),
        list(&["192.0.2.9", "/P/192.0.2.8"])
    );
    // A component that a path names goes first.
    let listener = plan
        .resources()
        .iter()
        .find(|one| one.component == "listener");
    assert_eq!(listener.unwrap().requires, ["last", "redirect"]);

    let short = document.replace("/Common/_sys_https_redirect", "redirect");
    let problem = compile(&Document::parse(&short).unwrap(), "east-a", &placement()).unwrap_err();
    assert!(problem.message.contains("full paths"), "{problem}");

    // A monitor has a kind of its own, and a path does not tell which.
    let monitor = POOL_WORKLOAD.replace(
        "load-balancing-mode: ratio-member",
        "monitor: [/Common/http]",
    );
    let problem = compile(&Document::parse(&monitor).unwrap(), "east-a", &placement()).unwrap_err();
    assert!(problem.message.contains("borrowed component"), "{problem}");
}

#[test]
fn literal_dimensions_align_and_collect_catalogue_links() {
    use bigip_control::{Desired, Value};

    let selected = workload(DIMENSIONED);
    assert_eq!(selected.resources().len(), 9);
    assert_eq!(
        selected,
        workload(&DIMENSIONED.replace("[site, cohort]", "[cohort, site]"))
    );
    for site in ["east", "west"] {
        let listener = format!("listener{{site={site}}}");
        let pool_id = format!("service{{site={site}}}");
        let position = |name| {
            selected
                .resources()
                .iter()
                .position(|resource| resource.component == name)
                .unwrap()
        };
        let listener_index = position(listener.as_str());
        assert_eq!(selected.dimensions(&listener).unwrap()["site"], site);
        let providers = [
            "common-rule".to_string(),
            format!("edge-rule{{cohort=blue,site={site}}}"),
            format!("edge-rule{{cohort=green,site={site}}}"),
            pool_id.clone(),
        ];
        assert_eq!(selected.resources()[listener_index].requires, providers);
        assert!(
            providers
                .iter()
                .all(|provider| position(provider.as_str()) < listener_index)
        );

        let Edit::Converge { desired, .. } = &selected.edits()[listener_index] else {
            panic!("expected managed listener");
        };
        assert_eq!(
            desired["default-pool"],
            Desired::Value(format!("/P/backend-{site}").as_str().into())
        );
        assert_eq!(
            desired["rules"],
            Desired::Value(Value::List(vec![
                format!("/P/rule-{site}-green").as_str().into(),
                format!("/P/rule-{site}-blue").as_str().into(),
                "/P/rule-common".into(),
            ]))
        );
        let Edit::Converge { desired, .. } = &selected.edits()[position(&pool_id)] else {
            panic!("expected managed pool");
        };
        assert_eq!(desired["description"], Desired::Value(site.into()));
    }
}

#[test]
fn literal_dimensions_reject_ambiguous_names_and_scalar_links() {
    for (before, after, expected) in [
        ("[green, blue]", "[green, green]", "unique nonempty"),
        ("[green, blue]", "[]", "unique nonempty"),
        ("[site, cohort]", "[site, site]", "repeats a dimension"),
        (
            "[site, cohort]",
            "[site, region]",
            "unknown dimension region",
        ),
        (
            "/P/rule-{site}-{cohort}",
            "/P/rule-{site}",
            "multiple components",
        ),
        (
            "description: {dimension: site}",
            "description: {dimension: cohort}",
            "unbound dimension cohort",
        ),
        (
            "name: /P/backend-{site}",
            "name: /P/backend-{cohort}",
            "unbound name dimension cohort",
        ),
    ] {
        let document = DIMENSIONED.replace(before, after);
        let problem =
            compile(&Document::parse(&document).unwrap(), "east-a", &placement()).unwrap_err();
        assert!(problem.message.contains(expected), "{problem}");
    }
}

#[test]
fn a_scalar_slot_reports_every_collected_dimension_value() {
    let document = DIMENSIONED.replacen("for_each: [site]", "", 1).replacen(
        "name: /P/listener-{site}",
        "name: /P/listener",
        1,
    );
    let problem =
        compile(&Document::parse(&document).unwrap(), "east-a", &placement()).unwrap_err();
    assert!(problem.message.contains("listener slot default-pool"));
    assert!(problem.message.contains("needs exactly one component"));
    assert!(problem.message.contains("site=east"));
    assert!(problem.message.contains("site=west"));
}

#[test]
fn json_dimensions_bound_the_cross_product_before_expansion() {
    let labels: Vec<_> = (0..101).map(|value| format!("v{value}")).collect();
    let mut document = serde_json::json!({
        "version": 1,
        "application": "checkout",
        "owner": "payments",
        "dimensions": {
            "site": {"values": ["east", "west"]},
            "cohort": {"values": ["blue", "green"]},
        },
        "components": {
            "backend": {
                "kind": "ltm/pool",
                "role": "edge",
                "for_each": ["site", "cohort"],
                "name": "/P/backend-{site}-{cohort}",
            },
        },
    });
    let expanded = workload(&document.to_string());
    assert_eq!(expanded.resources().len(), 4);
    for dimension in ["site", "cohort"] {
        document["dimensions"][dimension]["values"] = serde_json::json!(labels);
    }
    let oversized = Document::parse(&document.to_string()).unwrap();
    let problem = compile(&oversized, "east-a", &placement()).unwrap_err();
    assert!(problem.message.contains("at most 10000 instances"));
}

#[test]
fn estate_placement_keeps_native_names_and_borrowed_dependencies_authority_local() {
    let extra_pool = r"
  independent:
    kind: ltm/pool
    role: west
    name: /P/backend-east
";
    let placement = [
        ("edge".into(), "east-a".into()),
        ("west".into(), "west-a".into()),
    ]
    .into();
    let text = format!("{DIMENSIONED}{extra_pool}");
    let plans = compile_estate(&Document::parse(&text).unwrap(), &placement).unwrap();
    let east = &plans["east-a"];
    let west = &plans["west-a"];
    assert_eq!(west.resources().len(), 1);
    assert_eq!(west.resources()[0].key, pool("/P/backend-east"));
    assert!(
        east.resources()
            .iter()
            .any(|resource| resource.key == west.resources()[0].key)
    );
    assert!(
        east.resources()
            .iter()
            .any(|resource| resource.component == "common-rule")
    );
    assert!(
        east.resources()
            .iter()
            .any(|resource| resource.component == "edge-rule{cohort=blue,site=east}")
    );
    assert!(compile(&Document::parse(&text).unwrap(), "east-a", &placement).is_err());

    let remote_link = text.replace(
        "default-pool: {ref: service}",
        "default-pool: {ref: independent}",
    );
    let problem = compile_estate(&Document::parse(&remote_link).unwrap(), &placement).unwrap_err();
    assert!(
        problem
            .message
            .contains("slot default-pool on east-a cannot link to independent on west-a")
    );
}

fn selected_sites() -> bigip_control::estate::Placement {
    use bigip_control::estate::{Authority, AuthorityKind, Placement, Unit};

    let units = [("east-b", "east"), ("west-b", "west")].map(|(name, site)| Unit {
        name: name.into(),
        devices: vec![name.into()],
        labels: [("site".into(), site.into())].into(),
        ..Unit::default()
    });
    let authorities = [("edge-east", "east-b"), ("edge-west", "west-b")]
        .map(|(authority, name)| {
            (
                authority.into(),
                Authority {
                    kind: AuthorityKind::Ltm,
                    writer: name.into(),
                    members: [name.into()].into(),
                },
            )
        })
        .into();
    Placement {
        application: "checkout".into(),
        roles: [("edge".into(), Vec::from(units))].into(),
        authorities,
        ..Placement::default()
    }
}

fn selected_site_authorities() -> PlacementAuthorities {
    [(
        "edge".into(),
        [
            ("east-b".into(), "edge-east".into()),
            ("west-b".into(), "edge-west".into()),
        ]
        .into(),
    )]
    .into()
}

fn derived_site_document() -> Document {
    Document::parse(
        &DIMENSIONED
            .replace("site: {values: [east, west]}", "site: {from: placement}")
            .replace(
                "    management: borrowed
    for_each: [site, cohort]",
                "    role: edge
    management: borrowed
    for_each: [site, cohort]",
            ),
    )
    .unwrap()
}

#[test]
fn estate_site_labels_place_instances_and_keep_links_on_their_authority() {
    let document = derived_site_document();
    assert!(compile_estate(&document, &placement()).is_err());
    let mut placed = selected_sites();
    let mut same_members = placed.authorities["edge-east"].clone();
    same_members.kind = bigip_control::estate::AuthorityKind::Dns;
    placed.authorities.insert("dns-east".into(), same_members);
    let plans = compile_for_placement(&document, &placed, &selected_site_authorities()).unwrap();
    assert_eq!(plans.len(), 2);

    for site in ["east", "west"] {
        let authority = format!("edge-{site}");
        let plan = &plans[&authority];
        let listener = format!("listener{{site={site}}}");
        let service = format!("service{{site={site}}}");
        assert_eq!(plan.authority(), authority);
        assert_eq!(plan.resources().len(), 5);
        assert_eq!(plan.dimensions(&service).unwrap()["site"], site);
        let service = plan
            .resources()
            .iter()
            .find(|r| r.component == service)
            .unwrap();
        assert_eq!(service.key, pool(&format!("/P/backend-{site}")));
        let listener = plan
            .resources()
            .iter()
            .find(|r| r.component == listener)
            .unwrap();
        assert!(listener.requires.contains(&service.component));
        assert!(listener.requires.contains(&"common-rule".to_owned()));
    }
}

#[test]
fn estate_site_placement_refuses_missing_and_ambiguous_evidence() {
    use bigip_control::estate::Unit;

    let document = derived_site_document();
    let mut missing_site = selected_sites();
    missing_site.roles.get_mut("edge").unwrap()[0]
        .labels
        .clear();

    let mut repeated_site = selected_sites();
    repeated_site.roles.get_mut("edge").unwrap()[1]
        .labels
        .insert("site".into(), "east".into());

    let mut missing_authority = selected_sites();
    missing_authority.authorities.remove("edge-west");

    let mut wrong_authority = selected_sites();
    wrong_authority
        .authorities
        .get_mut("edge-east")
        .unwrap()
        .writer = "other".into();

    let mut repeated_unit = selected_sites();
    repeated_unit.roles.get_mut("edge").unwrap()[1].name = "east-b".into();

    let mut foreign_placement = selected_sites();
    foreign_placement.application = "other".into();
    for (placed, message) in [
        (missing_site, "without a site label"),
        (repeated_site, "unique nonempty identifier values"),
        (missing_authority, "absent from the placement"),
        (wrong_authority, "does not match unit"),
        (repeated_unit, "multiple selected units"),
        (foreign_placement, "different applications"),
    ] {
        let problem =
            compile_for_placement(&document, &placed, &selected_site_authorities()).unwrap_err();
        assert!(problem.message.contains(message), "{problem}");
    }

    let error = compile_for_placement(&document, &selected_sites(), &PlacementAuthorities::new())
        .unwrap_err();
    assert!(error.message.contains("no reviewed authority binding"));
    let unqualified_site = compile_for_placement(
        &Document::parse(POOL_WORKLOAD).unwrap(),
        &selected_sites(),
        &selected_site_authorities(),
    )
    .unwrap_err();
    assert!(
        unqualified_site
            .message
            .contains("does not select one authority")
    );

    let mut bindings = selected_site_authorities();
    bindings.insert(
        "remote".into(),
        [("other-b".into(), "other-east".into())].into(),
    );
    let mut remote = selected_sites();
    let mut isolated_authority = remote.authorities["edge-east"].clone();
    isolated_authority.writer = "other-b".into();
    isolated_authority.members = ["other-b".into()].into();
    remote
        .authorities
        .insert("other-east".into(), isolated_authority);
    remote.roles.insert(
        "remote".into(),
        vec![Unit {
            name: "other-b".into(),
            devices: vec!["other-b".into()],
            labels: [("site".into(), "east".into())].into(),
            ..Unit::default()
        }],
    );
    let remote_link = r"
version: 1
application: checkout
owner: payments
dimensions:
  site: {from: placement}
components:
  consumer:
    kind: ltm/virtual
    role: edge
    for_each: [site]
    name: /P/listener-{site}
    uses:
      default-pool: service
  service:
    kind: ltm/pool
    role: remote
    for_each: [site]
    name: /P/backend-{site}
";
    let problem = compile_for_placement(&Document::parse(remote_link).unwrap(), &remote, &bindings)
        .unwrap_err();
    assert!(
        problem
            .message
            .contains("on edge-east cannot link to service on other-east")
    );
}

#[test]
fn estate_recovers_a_native_workload_across_two_authorities_with_its_claims() {
    use bigip_execution::{FileStore, Store};

    let journal = std::env::temp_dir().join(format!(
        "bigip-native-workload-estate-{}",
        std::process::id()
    ));
    std::fs::create_dir(&journal).unwrap();
    let east = Fixture::with_pool("/P/shared", &[]);
    let west = Fixture::with_pool("/P/shared", &[]);
    let adaptor = estate_adaptor(&east, &west, Providers::journal(&journal).unwrap());
    let estate = Estate::new(adaptor, vec![]);
    let plan = compile_estate(&Document::parse(DISTRIBUTED).unwrap(), &estate_placement()).unwrap();
    let stage = Stage {
        name: "accept".into(),
        devices: vec!["west-a".into(), "east-a".into()],
    };
    let mut transaction = estate.transaction("checkout", &stage);
    let id = transaction.id();
    transaction.use_workload(&plan).unwrap();
    assert!(east.state().log.is_empty() && west.state().log.is_empty());
    let call = Call::new();
    let previews = transaction.preview(&call).unwrap();
    assert_eq!(
        previews
            .iter()
            .map(|(authority, _)| authority)
            .collect::<Vec<_>>(),
        ["west-a", "east-a"]
    );
    assert!(previews.iter().all(|(_, preview)| preview.creation_claims.is_some() && preview.typed_intent.is_some()));
    let prepared = transaction.prepare(&call).unwrap();
    let west_prepared_commits = west.state().commits;
    let east_prepared_commits = east.state().commits;

    let store = FileStore::open(&journal).unwrap();
    let record = store.get_estate(&id).unwrap().unwrap();
    for participant in record.participants {
        let run = store.get(&participant.run.unwrap()).unwrap().unwrap();
        assert_eq!(run.owner.as_deref(), Some("payments"));
        assert!(run.creation_claims.is_some());
        assert!(run.typed_intent.is_some());
    }

    west.fault_at(
        "PATCH",
        "/mgmt/tm/transaction/",
        bigip_transport_fixture::Point::AfterApply,
    );
    assert!(matches!(
        prepared.commit(&call),
        Err(bigip_control::Error::InDoubt(_))
    ));
    assert!(west.state().pools.contains_key("/P/checkout"));
    assert!(!east.state().pools.contains_key("/P/checkout"));
    drop(transaction);
    drop(estate);

    let adaptor = estate_adaptor(&east, &west, Providers::journal(&journal).unwrap());
    let recovered = Estate::new(adaptor.clone(), vec![]).recover(&call).unwrap();
    assert_eq!(recovered[0].id, id);
    assert_eq!(
        recovered[0].state,
        bigip_control::blocking::EstateState::Committed
    );
    assert_eq!(
        west.state().pools["/P/checkout"].mode,
        "least-connections-member"
    );
    assert_eq!(east.state().pools["/P/checkout"].mode, "ratio-member");
    for authority in ["east-a", "west-a"] {
        let claims = adaptor
            .device(authority)
            .unwrap()
            .claims(&[pool("/P/checkout")])
            .unwrap();
        assert_eq!(claims[0].as_ref().unwrap().owner, "payments");
        assert!(claims[0].as_ref().unwrap().creation.is_some());
    }
    assert_eq!(west.state().commits, west_prepared_commits + 1);
    assert_eq!(east.state().commits, east_prepared_commits + 1);
    std::fs::remove_dir_all(&journal).unwrap();
}

#[test]
fn retrying_a_refused_native_workload_participant_keeps_its_typed_claim_policy() {
    let east = Fixture::with_pool("/P/shared", &[]);
    let west = Fixture::with_pool("/P/shared", &[]);
    let adaptor = estate_adaptor(&east, &west, Providers::in_memory());
    let estate = Estate::new(adaptor.clone(), vec![]);
    let plan = compile_estate(&Document::parse(DISTRIBUTED).unwrap(), &estate_placement()).unwrap();
    let mut transaction = estate.transaction(
        "checkout",
        &Stage {
            name: "retry-on-refusal".into(),
            devices: vec!["east-a".into(), "west-a".into()],
        },
    );
    transaction.policy(bigip_control::blocking::ReleasePolicy::Retry);
    transaction.use_workload(&plan).unwrap();
    let call = Call::new();
    let prepared = transaction.prepare(&call).unwrap();
    let id = prepared.id().to_owned();
    west.fault("PATCH", "/mgmt/tm/transaction/", false);
    let outcomes = prepared.commit(&call).unwrap();
    assert_eq!(outcomes.len(), 2);
    let status = estate.status(&id).unwrap();
    assert_eq!(status.first_failure.unwrap().0, "west-a");
    let claims = adaptor
        .device("west-a")
        .unwrap()
        .claims(&[pool("/P/checkout")])
        .unwrap();
    let claim = claims[0].as_ref().unwrap();
    assert_eq!(claim.owner, "payments");
    assert_eq!(
        claim.creation.as_ref().unwrap().run,
        outcomes[1].1.run().id()
    );
}

#[test]
fn an_approved_noop_participant_cannot_write_after_the_baseline_changes() {
    let east = Fixture::with_pool("/P/shared", &[]);
    let west = Fixture::with_pool("/P/shared", &[]);
    let adaptor = estate_adaptor(&east, &west, Providers::in_memory());
    let estate = Estate::new(adaptor.clone(), vec![]);
    let document = POOL_WORKLOAD
        .split("  shared:")
        .next()
        .unwrap()
        .replace("/P/backend", "/P/shared")
        .replace("ratio-member", "round-robin");
    let plans = compile_estate(&Document::parse(&document).unwrap(), &placement()).unwrap();
    let mut stage = estate.transaction(
        "checkout",
        &Stage {
            name: "no-op".into(),
            devices: vec!["east-a".into()],
        },
    );
    let call = Call::new();
    stage
        .use_scoped_workload(&plans, "fixture endpoint".into(), false)
        .unwrap();
    let preview = stage.preview(&call).unwrap();
    assert_eq!(preview[0].1.units.as_slice(), &[]);
    let approval = stage.workload_approval(&preview).unwrap();
    let prepared = stage.prepare_approved_workload(&call, &approval).unwrap();
    assert_eq!(east.state().commits, 0);

    let device = adaptor.device("east-a").unwrap();
    let mut other = device.transaction(Some("operator-after-prepare"));
    other.set(
        &pool("/P/shared"),
        &["load-balancing-mode"],
        "ratio-member".into(),
    );
    assert!(other.commit(&call).unwrap().is_committed());

    assert!(matches!(
        prepared.commit(&call),
        Err(bigip_control::Error::Partial(_))
    ));
    assert_eq!(east.state().commits, 1);
    assert_eq!(east.state().pools["/P/shared"].mode, "ratio-member");
}

#[test]
fn copying_a_typed_device_draft_into_an_estate_preserves_its_binding_and_claims() {
    let east = Fixture::with_pool("/P/shared", &[]);
    let west = Fixture::with_pool("/P/shared", &[]);
    let adaptor = estate_adaptor(&east, &west, Providers::in_memory());
    let device = adaptor.device("east-a").unwrap();
    let estate = Estate::new(adaptor, vec![]);
    let mut stage = estate.transaction(
        "checkout",
        &Stage {
            name: "one".into(),
            devices: vec!["east-a".into()],
        },
    );
    stage.edit_each(|_, _| {}).unwrap();
    let mut altered = device.workload(&workload(POOL_WORKLOAD), None).unwrap();
    altered.set_owner("baseline");
    assert_eq!(
        stage.use_draft(&altered).unwrap_err().problem().code,
        "bigip.preview.changed"
    );
    let draft = device.workload(&workload(POOL_WORKLOAD), None).unwrap();
    stage.use_draft(&draft).unwrap();
    let call = Call::new();
    let (_, outcome) = stage.commit(&call).unwrap().pop().unwrap();
    assert!(outcome.is_committed());
    let claims = device.claims(&[pool("/P/backend")]).unwrap();
    assert_eq!(claims[0].as_ref().unwrap().owner, "payments");
}

#[test]
fn checked_workload_applies_and_reverts_all_literal_instances() {
    let (device, fixture) = fixture();
    let expanded = POOL_WORKLOAD
        .replace(
            "components:",
            "dimensions:\n  cohort: {values: [blue, green]}\ncomponents:",
        )
        .replace(
            "name: /P/backend",
            "for_each: [cohort]\n    name: /P/backend-{cohort}",
        );
    let call = Call::new();
    let compiled = workload(&expanded);
    let mut change = device.workload(&compiled, Some("cohort-pools")).unwrap();
    change.load(&call).unwrap();
    assert_eq!(change.preview().inverse().len(), 2);
    let outcome = change.commit(&call).unwrap();
    assert!(outcome.is_committed());
    let keys = [pool("/P/backend-blue"), pool("/P/backend-green")];
    let claims = device.claims(&keys).unwrap();
    for claim in claims {
        assert_eq!(claim.unwrap().owner, "payments");
    }
    {
        let state = fixture.state();
        assert_eq!(state.pools["/P/backend-blue"].mode, "ratio-member");
        assert_eq!(state.pools["/P/backend-green"].mode, "ratio-member");
    }
    let repeat = device
        .workload(&compiled, Some("cohort-converged"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(!repeat.is_committed());
    assert!(outcome.revert(&call).unwrap().is_committed());
    assert_eq!(device.claims(&keys).unwrap(), [None, None]);
    let state = fixture.state();
    assert!(!state.pools.contains_key("/P/backend-blue"));
    assert!(!state.pools.contains_key("/P/backend-green"));
    assert!(state.pools.contains_key("/P/shared"));
}

#[test]
fn checked_transaction_commits_and_reverts_without_writing_borrowed_pool() {
    let (device, fixture) = fixture();
    let call = Call::new();
    let shared = pool("/P/shared");
    device
        .adopt(
            &call,
            std::slice::from_ref(&shared),
            &claim("baseline"),
            None,
        )
        .unwrap();

    let mut tx = device
        .workload(&workload(POOL_WORKLOAD), Some("deploy-checkout"))
        .unwrap();
    assert_eq!(tx.owner(), Some("payments"));
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    let [inverse] = preview.inverse().try_into().unwrap();
    let inverse: bigip_control::Operation = inverse;
    assert_eq!(inverse.change, Change::Delete);
    assert_eq!(inverse.target, pool("/P/backend"));
    assert_eq!(preview.units.len(), 1);
    let outcome = tx.commit(&call).unwrap();
    assert!(outcome.is_committed());
    assert!(fixture.state().pools.contains_key("/P/backend"));
    assert_eq!(
        device.claims(std::slice::from_ref(&shared)).unwrap()[0]
            .as_ref()
            .unwrap()
            .owner,
        "baseline"
    );

    let backend = pool("/P/backend");
    let claims = device.claims(std::slice::from_ref(&backend)).unwrap();
    let created = claims[0].as_ref().unwrap();
    assert_eq!(created.owner, "payments");
    assert_eq!(created.creation.as_ref().unwrap().run, outcome.run().id());
    assert!(created.revision.is_some());
    assert_ne!(created.digest, "");

    assert!(outcome.revert(&call).unwrap().is_committed());
    assert!(!fixture.state().pools.contains_key("/P/backend"));
    assert_eq!(device.claims(&[backend]).unwrap(), [None]);
    assert!(fixture.state().pools.contains_key("/P/shared"));
    assert!(
        fixture
            .state()
            .log
            .iter()
            .all(|(method, path)| method == "GET" || !path.contains("~P~shared"))
    );
}

const BY_PATH: &str = r"
version: 1
application: checkout
owner: payments
components:
  listener:
    kind: ltm/virtual
    role: edge
    name: /P/by-path
    spec:
      destination: 192.0.2.10:80
      ip-protocol: tcp
      rules: [/Common/redirect]
";

fn redirect() -> ObjectRef {
    ObjectRef::new("ltm/rule", "/Common/redirect")
}

#[test]
fn an_object_that_only_a_path_names_is_never_owned() {
    let (device, fixture) = fixture();
    fixture.add_object(
        "ltm/rule",
        "/Common/redirect",
        &serde_json::json!({"apiAnonymous": "when HTTP_REQUEST { }"}),
    );
    let call = Call::new();
    let mut tx = device
        .workload(&workload(BY_PATH), Some("by-path"))
        .unwrap();
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    let outcome = tx.commit(&call).unwrap();
    assert!(outcome.is_committed());
    let server = fixture.state().virtual_server("/P/by-path").unwrap();
    assert_eq!(server["rules"], serde_json::json!(["/Common/redirect"]));
    let keys = [ObjectRef::new("ltm/virtual", "/P/by-path"), redirect()];
    let claims = device.claims(&keys).unwrap();
    assert_eq!(claims[0].as_ref().unwrap().owner, "payments");
    assert_eq!(claims[1], None);

    assert!(outcome.revert(&call).unwrap().is_committed());
    assert!(fixture.state().virtual_server("/P/by-path").is_none());
    assert_eq!(device.claims(&keys).unwrap(), [None, None]);
    let state = fixture.state();
    let writes = state.log.iter().filter(|(method, _)| method != "GET");
    assert!(
        !writes
            .into_iter()
            .any(|(_, path)| path.contains("/ltm/rule"))
    );
    assert!(state.gtm["ltm/rule"].contains_key("/Common/redirect"));
}

#[test]
fn a_path_that_names_no_object_stops_before_a_write() {
    let (device, fixture) = fixture();
    let call = Call::new();
    let mut tx = device
        .workload(&workload(BY_PATH), Some("no-rule"))
        .unwrap();
    tx.load(&call).unwrap();
    let blockers = tx.preview().blockers.clone();
    let [blocker] = blockers.as_slice() else {
        panic!("{blockers:?}")
    };
    assert_eq!(blocker.code, "bigip.preview.absent");
    assert!(blocker.message.contains("/Common/redirect"), "{blocker}");
    assert!(tx.commit(&call).is_err());
    let state = fixture.state();
    assert!(
        state.log.iter().all(|(method, _)| method == "GET"),
        "{:?}",
        state.log
    );
}

#[test]
fn the_revert_of_a_workload_keeps_an_adoption_with_a_list() {
    let (device, fixture) = fixture();
    let call = Call::new();
    let backend = [pool("/P/backend")];
    let mut make = device.transaction(None);
    make.add(&backend[0], []);
    assert!(make.commit(&call).unwrap().is_committed());
    let mut list = claim("payments");
    list.managed = vec!["load-balancing-mode".into()];
    device.adopt(&call, &backend, &list, None).unwrap();
    let adopted = device.claims(&backend).unwrap();
    fixture.state().pools.remove("/P/backend");

    let mut tx = device
        .workload(&workload(POOL_WORKLOAD), Some("made-again"))
        .unwrap();
    let outcome = tx.commit(&call).unwrap();
    assert!(outcome.is_committed());
    assert!(outcome.revert(&call).unwrap().is_committed());
    assert!(!fixture.state().pools.contains_key("/P/backend"));
    assert_eq!(device.claims(&backend).unwrap(), adopted);
}

#[test]
fn dependency_that_disappeared_after_admission_refuses_to_apply() {
    let (device, fixture) = fixture();
    let call = Call::new();
    let mut transaction = device
        .workload(&workload(POOL_WORKLOAD), Some("needs-shared"))
        .unwrap();
    let run = transaction.submit(&call).unwrap();

    let mut remove = device.transaction(Some("remove-shared"));
    remove.delete(&pool("/P/shared"));
    assert!(remove.commit(&call).unwrap().is_committed());
    let error = run.outcome(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.preview.absent");
    assert!(!fixture.state().pools.contains_key("/P/backend"));
}

#[test]
fn a_baseline_claim_after_admission_blocks_a_workload_write() {
    let (device, fixture) = fixture();
    let call = Call::new();
    let document = POOL_WORKLOAD
        .replace("name: /P/backend", "name: /P/shared")
        .split("  shared:")
        .next()
        .unwrap()
        .to_owned();
    let mut transaction = device
        .workload(&workload(&document), Some("claimed-workload"))
        .unwrap();
    let run = transaction.submit(&call).unwrap();
    device
        .adopt(&call, &[pool("/P/shared")], &claim("baseline"), None)
        .unwrap();
    let error = run.outcome(&call).unwrap_err();
    assert_eq!(error.problem().class, Class::Conflict);
    assert_eq!(error.problem().code, "bigip.ownership.other");
    assert_eq!(fixture.state().commits, 0);
}

#[test]
fn a_lost_workload_commit_reply_reserves_then_claims_the_object_after_restart() {
    use bigip_execution::{FileStore, Store, claim_id};

    let journal = std::env::temp_dir().join(format!(
        "bigip-native-workload-creation-{}",
        std::process::id()
    ));
    std::fs::create_dir(&journal).unwrap();
    let (device, fixture) = fixture_with(Providers::journal(&journal).unwrap());
    let call = Call::new();
    let key = pool("/P/backend");
    let mut tx = device
        .workload(&workload(POOL_WORKLOAD), Some("lost-workload-reply"))
        .unwrap();
    fixture.fault_at(
        "PATCH",
        "/mgmt/tm/transaction/",
        bigip_transport_fixture::Point::AfterApply,
    );
    assert!(matches!(
        tx.commit(&call),
        Err(bigip_control::Error::InDoubt(_))
    ));
    let run_id = tx.run().unwrap().id().to_owned();
    drop(tx);
    drop(device);

    let reopened = Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(fixture.clone())),
        )],
        Providers::journal(&journal).unwrap(),
    )
    .unwrap();
    let device = reopened.device("east-a").unwrap();
    let journal_store = FileStore::open(&journal).unwrap();
    let reservation = journal_store
        .get_claim(&claim_id("east-a", &key))
        .unwrap()
        .unwrap();
    assert_eq!(reservation.pending_run(), Some(run_id.as_str()));
    assert_eq!(device.claims(std::slice::from_ref(&key)).unwrap(), [None]);

    let mut competing = device.transaction(Some("competing-write"));
    competing.set_owner("payments");
    competing.set(&key, &["description"], "changed by concurrent run".into());
    let blocked = competing.submit(&call).unwrap_err();
    assert_eq!(blocked.problem().code, "bigip.ownership.active");
    let blocked = device
        .adopt(&call, std::slice::from_ref(&key), &claim("payments"), None)
        .unwrap_err();
    assert_eq!(blocked.problem().code, "bigip.ownership.active");

    let outcome = reopened.run(&run_id).unwrap().outcome(&call).unwrap();
    assert!(outcome.is_committed());
    assert_eq!(fixture.state().commits, 1);
    assert_eq!(fixture.state().pools["/P/backend"].mode, "ratio-member");
    let claims = device.claims(&[key]).unwrap();
    let confirmed = claims[0].as_ref().unwrap();
    assert_eq!(confirmed.owner, "payments");
    assert!(confirmed.pending_run().is_none());
    assert_eq!(confirmed.creation.as_ref().unwrap().run, run_id);
    std::fs::remove_dir_all(&journal).unwrap();
}

#[test]
fn a_new_process_finds_the_run_of_the_same_change_only() {
    let journal =
        std::env::temp_dir().join(format!("bigip-native-workload-find-{}", std::process::id()));
    std::fs::create_dir(&journal).unwrap();
    let (device, fixture) = fixture_with(Providers::journal(&journal).unwrap());
    let call = Call::new();
    let draft = |device: &Device, text: &str| {
        device
            .workload(&workload(text), Some("find-backend"))
            .unwrap()
    };
    let mut first = draft(&device, POOL_WORKLOAD);
    assert!(first.find_run().unwrap().is_none());
    assert!(first.run().is_none());
    fixture.fault_at(
        "PATCH",
        "/mgmt/tm/transaction/",
        bigip_transport_fixture::Point::AfterApply,
    );
    assert!(matches!(
        first.commit(&call),
        Err(bigip_control::Error::InDoubt(_))
    ));
    drop(first);
    drop(device);

    let adaptor = Adaptor::open(
        ["east-a", "west-a"].map(|authority| {
            let connection = Connection::exchange(fixture.clone());
            (authority, RestDriver::new(connection))
        }),
        Providers::journal(&journal).unwrap(),
    )
    .unwrap();
    let device = adaptor.device("east-a").unwrap();
    let mut again = draft(&device, POOL_WORKLOAD);
    let run = again.find_run().unwrap().unwrap();
    assert!(run.outcome(&call).unwrap().is_committed());
    // The found run is the run of the draft, so a commit sends nothing.
    assert!(again.commit(&call).unwrap().is_committed());
    assert_eq!(fixture.state().commits, 1);

    let reused = |mut tx: bigip_control::blocking::Transaction| {
        let error = tx.find_run().unwrap_err();
        assert_eq!(error.problem().code, "bigip.request.reused");
        assert!(tx.run().is_none());
    };
    reused(draft(
        &device,
        &POOL_WORKLOAD.replace("ratio-member", "least-connections-member"),
    ));
    reused(draft(
        &device,
        &POOL_WORKLOAD.replace("owner: payments", "owner: platform"),
    ));
    // The same edits without the claims of a workload, then on another device.
    for (authority, claims) in [("east-a", false), ("west-a", true)] {
        let mut tx = adaptor
            .device(authority)
            .unwrap()
            .transaction(Some("find-backend"));
        if claims {
            tx.set_owner("payments");
        }
        for edit in again.edits() {
            tx.push(edit.clone());
        }
        reused(tx);
    }
    std::fs::remove_dir_all(&journal).unwrap();
}

#[test]
fn converging_an_existing_object_does_not_adopt_it() {
    let (device, fixture) = fixture();
    let call = Call::new();
    let document = POOL_WORKLOAD
        .replace("name: /P/backend", "name: /P/shared")
        .split("  shared:")
        .next()
        .unwrap()
        .to_owned();
    let mut transaction = device
        .workload(&workload(&document), Some("existing-unclaimed"))
        .unwrap();
    assert!(transaction.commit(&call).unwrap().is_committed());
    assert_eq!(fixture.state().pools["/P/shared"].mode, "ratio-member");
    assert_eq!(device.claims(&[pool("/P/shared")]).unwrap(), [None]);
}

#[test]
fn a_native_workload_cannot_append_an_edit_to_a_borrowed_object() {
    let (device, fixture) = fixture();
    let call = Call::new();
    let mut tx = device
        .workload(&workload(POOL_WORKLOAD), Some("appended-edit"))
        .unwrap();
    tx.load(&call).unwrap();
    let before = fixture.state().log.len();
    tx.set(
        &pool("/P/shared"),
        &["description"],
        "changed by workload".into(),
    );
    let preview = tx.preview();
    assert_eq!(preview.blockers[0].code, "bigip.preview.changed");
    assert_eq!(preview.units.len(), 0);
    let problem = tx.submit(&call).unwrap_err();
    assert_eq!(problem.problem().code, "bigip.preview.changed");
    assert_eq!(fixture.state().log.len(), before);
}

#[test]
fn a_restored_plan_binds_the_original_owner_and_edits() {
    let (device, fixture) = fixture();
    let call = Call::new();
    let mut original = device
        .workload(&workload(POOL_WORKLOAD), Some("restore-typed-workload"))
        .unwrap();
    original.load(&call).unwrap();
    let stored = original.stored();
    assert_eq!(stored["digest"], original.preview().digest());

    let mut changed_owner = stored.clone();
    changed_owner["owner"] = serde_json::json!("baseline");
    let problem = device.restore(&changed_owner).unwrap_err();
    assert_eq!(problem.problem().code, "bigip.preview.changed");

    let mut changed_edits = stored.clone();
    changed_edits["edits"].as_array_mut().unwrap().pop();
    let problem = device.restore(&changed_edits).unwrap_err();
    assert_eq!(problem.problem().code, "bigip.preview.changed");

    let mut changed_after_restore = device.restore(&stored).unwrap();
    changed_after_restore.set_owner("baseline");
    let problem = changed_after_restore.commit(&call).unwrap_err();
    assert_eq!(problem.problem().code, "bigip.preview.changed");
    assert_eq!(fixture.state().commits, 0);

    let mut restored = device.restore(&stored).unwrap();
    assert!(restored.commit(&call).unwrap().is_committed());
    assert_eq!(fixture.state().commits, 1);
}

#[test]
fn the_executor_rechecks_the_typed_intent_from_the_file_journal() {
    use bigip_execution::{FileStore, Store};

    let journal = std::env::temp_dir().join(format!(
        "bigip-native-workload-intent-{}",
        std::process::id()
    ));
    std::fs::create_dir(&journal).unwrap();
    let (device, fixture) = fixture_with(Providers::journal(&journal).unwrap());
    let call = Call::new();
    let mut tx = device
        .workload(&workload(POOL_WORKLOAD), Some("recorded-typed-workload"))
        .unwrap();
    let run = tx.submit(&call).unwrap();

    let journal_store = FileStore::open(&journal).unwrap();
    let mut record = journal_store.get(run.id()).unwrap().unwrap();
    assert!(record.typed_intent.is_some());
    record.owner = Some("baseline".into());
    journal_store.put(&record).unwrap();

    let problem = run.outcome(&call).unwrap_err();
    assert_eq!(problem.problem().code, "bigip.preview.changed");
    assert_eq!(fixture.state().commits, 0);
    std::fs::remove_dir_all(&journal).unwrap();
}

#[test]
fn a_refused_creation_releases_its_reserved_name() {
    use bigip_control::Problem;
    use bigip_execution::{FileStore, Store, claim_id};
    use bigip_transport::{HttpExchange, HttpReply, HttpRequest};

    struct RefuseCommit(Fixture);

    impl HttpExchange for RefuseCommit {
        fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            if request.method == "PATCH" && request.path.starts_with("/mgmt/tm/transaction/") {
                return Ok(HttpReply {
                    status: 400,
                    headers: Vec::new(),
                    body: br#"{"message":"fixture refused commit"}"#.to_vec(),
                });
            }
            self.0.exchange(call, request)
        }
    }

    let journal = std::env::temp_dir().join(format!(
        "bigip-native-workload-refused-create-{}",
        std::process::id()
    ));
    std::fs::create_dir(&journal).unwrap();
    let fixture = Fixture::with_pool("/P/shared", &[]);
    let adaptor = Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(RefuseCommit(fixture.clone()))),
        )],
        Providers::journal(&journal).unwrap(),
    )
    .unwrap();
    let device = adaptor.device("east-a").unwrap();
    let call = Call::new();
    let key = pool("/P/backend");
    let mut tx = device
        .workload(&workload(POOL_WORKLOAD), Some("refused-create"))
        .unwrap();
    let error = tx.commit(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.rest.400");
    assert!(!fixture.state().pools.contains_key("/P/backend"));

    let store = FileStore::open(&journal).unwrap();
    assert!(
        store
            .get_claim(&claim_id("east-a", &key))
            .unwrap()
            .is_none()
    );
    std::fs::remove_dir_all(&journal).unwrap();
}

const INVENTORY: &str = r"
version: 1
application: checkout
owner: payments
dimensions:
  site: {from: placement}
  region: {from: inventory}
  tier: {from: inventory, label: service-tier}
  cohort: {values: [green, blue]}
components:
  listener:
    kind: ltm/virtual
    role: edge
    for_each: [site, region]
    name: /P/listener-{region}-{site}
    uses:
      default-pool: service
  service:
    kind: ltm/pool
    role: edge
    for_each: [tier, site, region]
    name: /P/backend-{region}-{site}
    spec:
      description: {dimension: tier}
  canary:
    kind: ltm/pool
    role: edge
    for_each: [region, site, cohort]
    name: /P/canary-{cohort}
";

fn inventory_sites() -> bigip_control::estate::Placement {
    let mut placed = selected_sites();
    let units = placed.roles.get_mut("edge").unwrap();
    for (unit, region, tier) in [(0, "emea", "gold"), (1, "apac", "silver")] {
        units[unit].labels.insert("region".into(), region.into());
        units[unit]
            .labels
            .insert("service-tier".into(), tier.into());
    }
    placed
}

#[test]
fn inventory_labels_bind_together_for_each_selected_unit() {
    let document = Document::parse(INVENTORY).unwrap();
    let plans =
        compile_for_placement(&document, &inventory_sites(), &selected_site_authorities()).unwrap();
    assert_eq!(plans.len(), 2);
    for (site, region, tier) in [("east", "emea", "gold"), ("west", "apac", "silver")] {
        let plan = &plans[&format!("edge-{site}")];
        // The labels of one unit are one binding, not a cross product.
        let names: Vec<_> = plan
            .resources()
            .iter()
            .map(|resource| resource.key.name.as_deref().unwrap())
            .collect();
        assert_eq!(names.len(), 4, "{names:?}");
        for name in [
            format!("/P/listener-{region}-{site}"),
            format!("/P/backend-{region}-{site}"),
            "/P/canary-blue".into(),
            "/P/canary-green".into(),
        ] {
            assert!(names.contains(&name.as_str()), "{names:?}");
        }
        let service = format!("service{{region={region},site={site},tier={tier}}}");
        let bound = plan.dimensions(&service).unwrap();
        assert_eq!(bound["region"], region);
        assert_eq!(bound["tier"], tier);
        let listener = plan
            .resources()
            .iter()
            .find(|resource| resource.component.starts_with("listener"))
            .unwrap();
        assert_eq!(listener.requires, [service]);
    }
}

#[test]
fn inventory_dimensions_refuse_missing_shared_and_unplaced_labels() {
    let refused = |document: &str, placed: &bigip_control::estate::Placement| {
        compile_for_placement(
            &Document::parse(document).unwrap(),
            placed,
            &selected_site_authorities(),
        )
        .unwrap_err()
        .message
    };
    let mut missing = inventory_sites();
    missing.roles.get_mut("edge").unwrap()[1]
        .labels
        .remove("service-tier");
    assert!(refused(INVENTORY, &missing).contains("without a service-tier label"));

    let by_region = INVENTORY.split("  listener:").next().unwrap().to_owned()
        + r"
  regional:
    kind: ltm/pool
    role: edge
    for_each: [region]
    name: /P/regional
";
    assert!(
        compile_for_placement(
            &Document::parse(&by_region).unwrap(),
            &inventory_sites(),
            &selected_site_authorities()
        )
        .is_ok()
    );
    let mut shared = inventory_sites();
    shared.roles.get_mut("edge").unwrap()[1]
        .labels
        .insert("region".into(), "emea".into());
    assert!(refused(&by_region, &shared).contains("dimension region needs unique"));

    let mut unsafe_label = inventory_sites();
    unsafe_label.roles.get_mut("edge").unwrap()[0]
        .labels
        .insert("region".into(), "a/b".into());
    assert!(refused(&by_region, &unsafe_label).contains("identifier values"));

    let renamed = INVENTORY.replace("region: {from: inventory}", "region: {from: placement}");
    assert!(refused(&renamed, &inventory_sites()).contains("from inventory"));

    let problem = compile_estate(&Document::parse(INVENTORY).unwrap(), &placement()).unwrap_err();
    assert!(problem.message.contains("selected units"), "{problem}");
}

const PACK: &str = r"
pack: acme
version: 2
kinds:
  internet-service:
    parameters:
      name: {type: string}
      mode: {type: string, default: ratio-member}
      inspected: {type: boolean, default: false}
      common: {type: component}
    components:
      entry:
        kind: ltm/virtual
        role: edge
        name: '/P/{name}-{cohort}'
        for_each: [cohort]
        spec:
          default-pool: {ref: backend}
        uses:
          rules: [inspect, common]
      backend:
        kind: ltm/pool
        role: edge
        name: '/P/{name}-pool-{cohort}'
        for_each: [cohort]
        spec:
          load-balancing-mode: {parameter: mode}
      inspect:
        kind: ltm/rule
        management: borrowed
        name: /P/inspect
        when: inspected
  pair:
    parameters:
      shared: {type: component}
    components:
      one:
        kind: acme/internet-service
        spec: {name: one, common: {ref: shared}}
      two:
        kind: acme/internet-service
        spec: {name: two, common: {ref: shared}, inspected: true}
";

const COMPOSED: &str = r"
version: 1
application: checkout
owner: payments
packs: {acme: 2}
dimensions:
  cohort: {values: [blue, green]}
components:
  shop:
    kind: acme/internet-service
    spec: {name: shop, common: edge-rule}
  edge-rule:
    kind: ltm/rule
    management: borrowed
    name: /P/edge
";

fn packs() -> Packs {
    Packs::new([Pack::parse(PACK).unwrap()]).unwrap()
}

fn expanded(text: &str) -> Result<Workload, bigip_control::Problem> {
    let document = Document::parse(text)?.expand(&packs())?;
    compile(&document, "east-a", &placement())
}

#[test]
fn a_composite_kind_expands_before_its_dimensions_and_names_its_origin() {
    let plan = expanded(COMPOSED).unwrap();
    assert_eq!(plan, expanded(COMPOSED).unwrap());
    let ids: Vec<_> = plan
        .resources()
        .iter()
        .map(|resource| resource.component.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "edge-rule",
            "shop.backend{cohort=blue}",
            "shop.backend{cohort=green}",
            "shop.entry{cohort=blue}",
            "shop.entry{cohort=green}",
        ]
    );
    let entry = &plan.resources()[3];
    assert_eq!(entry.key.name.as_deref(), Some("/P/shop-blue"));
    assert_eq!(entry.requires, ["edge-rule", "shop.backend{cohort=blue}"]);
    assert_eq!(
        entry.origin,
        Some(Origin {
            component: "shop".into(),
            kinds: vec!["acme/internet-service".into()],
            version: 2,
        })
    );
    assert_eq!(plan.resources()[0].origin, None);

    // The condition adds the component and its reference in list order.
    let inspected = expanded(&COMPOSED.replace("name: shop,", "name: shop, inspected: true,"));
    let inspected = inspected.unwrap();
    let entry = inspected
        .resources()
        .iter()
        .find(|resource| resource.component == "shop.entry{cohort=blue}")
        .unwrap();
    assert!(entry.requires.contains(&"shop.inspect".to_owned()));
    assert_eq!(inspected.resources().len(), 6);
}

#[test]
fn nested_composite_kinds_keep_logical_names_and_component_parameters() {
    let nested = COMPOSED
        .replace("acme/internet-service", "acme/pair")
        .replace("{name: shop, common: edge-rule}", "{shared: edge-rule}");
    let plan = expanded(&nested).unwrap();
    let two = plan
        .resources()
        .iter()
        .find(|resource| resource.component == "shop.two.entry{cohort=green}")
        .unwrap();
    assert!(two.requires.contains(&"edge-rule".to_owned()));
    assert!(two.requires.contains(&"shop.two.inspect".to_owned()));
    let origin = two.origin.as_ref().unwrap();
    assert_eq!(origin.component, "shop");
    assert_eq!(origin.kinds, ["acme/pair", "acme/internet-service"]);
}

#[test]
fn an_expansion_refuses_unknown_versions_parameters_and_recursion() {
    for (before, after, expected) in [
        ("acme: 2", "acme: 1", "pack acme version 1 is not supplied"),
        ("internet-service", "missing", "has no kind missing"),
        ("name: shop,", "", "needs the parameter name"),
        ("name: shop,", "name: 7,", "needs a text value"),
        ("name: shop,", "name: shop, port: 1,", "no parameter port"),
        (
            "common: edge-rule",
            "common: absent",
            "unknown component absent",
        ),
        ("cohort: {values", "name: {values", "name of a dimension"),
        (
            "    spec: {name: shop",
            "    role: edge\n    spec: {name: shop",
            "takes only parameters",
        ),
        (
            "    management: borrowed",
            "    management: borrowed\n    when: x",
            "condition outside",
        ),
    ] {
        let problem = expanded(&COMPOSED.replace(before, after)).unwrap_err();
        assert!(problem.message.contains(expected), "{expected}: {problem}");
    }
    let unexpanded = compile(&Document::parse(COMPOSED).unwrap(), "east-a", &placement());
    assert!(unexpanded.unwrap_err().message.contains("expand"));

    let recursive = PACK.replace(
        "        kind: acme/internet-service\n        spec: {name: one, common: {ref: shared}}",
        "        kind: acme/pair\n        spec: {shared: {ref: shared}}",
    );
    assert_ne!(recursive, PACK);
    let recursive = Packs::new([Pack::parse(&recursive).unwrap()]).unwrap();
    let nested = COMPOSED
        .replace("acme/internet-service", "acme/pair")
        .replace("{name: shop, common: edge-rule}", "{shared: edge-rule}");
    let problem = Document::parse(&nested)
        .unwrap()
        .expand(&recursive)
        .unwrap_err();
    assert!(problem.message.contains("inside itself"), "{problem}");

    let mandatory = PACK.replace(
        "default-pool: {ref: backend}",
        "default-pool: {ref: inspect}",
    );
    let mandatory = Packs::new([Pack::parse(&mandatory).unwrap()]).unwrap();
    let problem = Document::parse(COMPOSED)
        .unwrap()
        .expand(&mandatory)
        .unwrap_err();
    assert!(
        problem.message.contains("condition leaves out"),
        "{problem}"
    );

    let pack = Pack::parse(PACK).unwrap();
    assert!(Packs::new([pack.clone(), pack]).is_err());
}

#[test]
fn a_secret_parameter_takes_a_token_and_never_shows_a_value() {
    let pack = r"
pack: acme
version: 1
kinds:
  probe:
    parameters:
      credential: {type: secret}
    components:
      monitor:
        kind: ltm/monitor/http
        role: edge
        name: /P/probe
        spec:
          password: {parameter: credential}
";
    let packs = Packs::new([Pack::parse(pack).unwrap()]).unwrap();
    let document = |credential: &str| {
        Document::parse(&format!(
            "{{version: 1, application: checkout, owner: payments, packs: {{acme: 1}}, components: {{
                health: {{kind: acme/probe, spec: {{credential: {credential}}}}}}}}}"
        ))
        .unwrap()
        .expand(&packs)
    };
    let plan = compile(
        &document("{secret: probe, version: '3'}").unwrap(),
        "east-a",
        &placement(),
    )
    .unwrap();
    assert!(
        plan.edits()
            .iter()
            .any(|edit| matches!(edit, Edit::Secret { token, .. } if token.version() == Some("3")))
    );
    let problem = document("fixture-clear-password").unwrap_err();
    assert!(problem.message.contains("secret token"));
    assert!(!format!("{problem:?}").contains("fixture-clear-password"));
}

#[test]
fn an_expanded_composite_applies_converges_and_reverts_as_one_workload() {
    let pack = PACK
        .replace("          rules: [inspect, common]\n", "")
        .replace("        uses:\n", "");
    let pack = pack
        .replace("        kind: ltm/virtual", "        kind: ltm/pool")
        .replace(
            "        spec:\n          default-pool: {ref: backend}\n",
            "",
        );
    let packs = Packs::new([Pack::parse(&pack).unwrap()]).unwrap();
    let text = COMPOSED
        .replace("    kind: ltm/rule", "    kind: ltm/pool")
        .replace("/P/edge", "/P/shared");
    let document = Document::parse(&text).unwrap().expand(&packs).unwrap();
    let plan = compile(&document, "east-a", &placement()).unwrap();
    let (device, fixture) = fixture();
    let call = Call::new();
    let outcome = device
        .workload(&plan, Some("composed"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(outcome.is_committed());
    let names = [
        "/P/shop-blue",
        "/P/shop-green",
        "/P/shop-pool-blue",
        "/P/shop-pool-green",
    ];
    for name in names {
        assert!(fixture.state().pools.contains_key(name), "{name}");
    }
    let repeat = device
        .workload(&plan, Some("composed-again"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(!repeat.is_committed());
    assert!(outcome.revert(&call).unwrap().is_committed());
    let state = fixture.state();
    assert!(names.iter().all(|name| !state.pools.contains_key(*name)));
    assert!(state.pools.contains_key("/P/shared"));
}

const RULE: &str = "when HTTP_REQUEST {\n    HTTP::respond 200 content \"ok\"\n}";

fn content_document(digest: &str) -> String {
    format!(
        "
version: 1
application: checkout
owner: payments
components:
  health:
    kind: ltm/rule
    role: edge
    name: /P/health
    document: {{artifact: '{digest}', format: irule}}
"
    )
}

/// A plan for the rule with the content of one digest.
fn rule_plan(artefacts: &Artefacts, digest: &str) -> Workload {
    let document = Document::parse(&content_document(digest)).unwrap();
    assert_eq!(document.artefacts().collect::<Vec<_>>(), [digest]);
    let plan = compile(
        &artefacts.resolve(&document).unwrap(),
        "east-a",
        &placement(),
    )
    .unwrap();
    assert_eq!(plan.resources()[0].artefact.as_deref(), Some(digest));
    plan
}

#[test]
fn a_content_artefact_replaces_a_rule_by_its_digest_and_reverts() {
    let mut artefacts = Artefacts::default();
    let changed = RULE.replace("200", "503");
    let digest = artefacts.add(changed.clone());
    assert_ne!(digest, artefacts.add(RULE));
    let (device, fixture) = fixture();
    fixture
        .state()
        .gtm
        .entry("ltm/rule".into())
        .or_default()
        .insert(
            "/P/health".into(),
            bigip_transport_fixture::gtm::object(
                "ltm/rule",
                "/P/health",
                100,
                &serde_json::json!({"apiAnonymous": RULE}),
            ),
        );
    let stored = || fixture.state().gtm["ltm/rule"]["/P/health"]["apiAnonymous"].clone();
    let call = Call::new();
    let plan = rule_plan(&artefacts, &digest);
    let outcome = device
        .workload(&plan, Some("rule"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(outcome.is_committed());
    assert_eq!(stored(), changed.as_str());
    let repeat = device
        .workload(&plan, Some("rule-again"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(!repeat.is_committed());
    assert!(outcome.revert(&call).unwrap().is_committed());
    assert_eq!(stored(), RULE);
}

#[test]
fn a_new_rule_previews_its_artefact_commits_and_reverts() {
    let mut artefacts = Artefacts::default();
    let digest = artefacts.add(RULE);
    let (device, fixture) = fixture();
    let call = Call::new();
    let mut tx = device
        .workload(&rule_plan(&artefacts, &digest), None)
        .unwrap();
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert_eq!(preview.blockers, []);
    let native = &preview.units[0].native;
    assert!(native.contains("/mgmt/tm/ltm/rule"), "{native}");
    let applied = tx.commit(&call).unwrap();
    assert!(fixture.state().gtm.contains_key("ltm/rule"));
    applied.revert(&call).unwrap();
    assert!(fixture.state().gtm["ltm/rule"].is_empty());
}

const NATIVE_APPLICATION: &str = r"
version: 1
application: shop
owner: web-team
components:
  health:
    kind: ltm/monitor/http
    role: edge
    name: /P/shop-health
    spec: {interval: 5, timeout: 16}
  backend:
    kind: ltm/pool
    role: edge
    name: /P/shop-pool
    uses: {monitor: health}
  listener:
    kind: ltm/virtual
    role: edge
    name: /P/shop
    spec:
      destination: 192.0.2.10:80
      ip-protocol: tcp
      default-pool: {ref: backend}
";

#[test]
fn a_preview_is_ready_only_when_each_create_has_a_record() {
    let (device, fixture) = fixture();
    let blockers = |text: &str| {
        let mut tx = device.workload(&workload(text), Some("shop")).unwrap();
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.is_ready(), preview.blockers.is_empty());
        let messages = preview.blockers.iter().map(|one| one.message.clone());
        messages.collect::<Vec<_>>()
    };
    assert_eq!(blockers(NATIVE_APPLICATION), <[String; 0]>::default());
    let other = format!(
        "{NATIVE_APPLICATION}  answers:\n    kind: ltm/auth/radius-server\n    role: edge\n    name: /P/answers\n"
    );
    let found = blockers(&other);
    let missing = "no capability record for create of ltm/auth/radius-server";
    assert!(found.iter().any(|one| one.contains(missing)), "{found:?}");
    assert_eq!(fixture.state().commits, 0);
}

#[test]
fn content_artefacts_refuse_absent_malformed_and_unsupported_content() {
    let mut artefacts = Artefacts::default();
    let digest = artefacts.add(RULE);
    let resolve = |text: &str| artefacts.resolve(&Document::parse(text).unwrap());
    let place = |document: &Document| compile(document, "east-a", &placement()).unwrap_err();

    let unresolved = place(&Document::parse(&content_document(&digest)).unwrap());
    assert!(unresolved.message.contains("needs the content of sha256:"));

    let absent = format!("sha256:{}", "0".repeat(64));
    let problem = resolve(&content_document(&absent)).unwrap_err();
    assert_eq!(problem.class, Class::MissingInput);
    for malformed in ["md5:00".to_owned(), digest.to_uppercase()] {
        let problem = resolve(&content_document(&malformed)).unwrap_err();
        assert!(problem.message.contains("needs an artefact"), "{problem}");
    }
    for (before, after) in [
        ("format: irule", "format: awaf-json"),
        ("kind: ltm/rule", "kind: ltm/pool"),
        ("kind: ltm/rule", "kind: asm/policy"),
    ] {
        let document = resolve(&content_document(&digest).replace(before, after)).unwrap();
        assert!(
            place(&document)
                .message
                .contains("requires a content codec")
        );
    }
    let borrowed = content_document(&digest).replace("role: edge", "management: borrowed");
    assert!(
        place(&resolve(&borrowed).unwrap())
            .message
            .contains("cannot declare writes")
    );
}

const DEFERRED: &str = r"
version: 1
application: checkout
owner: payments
components:
  service:
    kind: ltm/pool
    role: edge
    name: /P/backend
    spec:
      load-balancing-mode: {deferred: capacity.mode}
      description: {deferred: capacity.note}
";

#[test]
fn a_deferred_input_shows_in_the_preview_and_stops_before_a_write() {
    let document = Document::parse(DEFERRED).unwrap();
    assert_eq!(
        document.deferred().into_iter().collect::<Vec<_>>(),
        ["capacity.mode", "capacity.note"]
    );
    let partial = document
        .supply(&[("capacity.note".to_owned(), "from host".into())].into())
        .unwrap();
    assert_eq!(partial.deferred().len(), 1);
    let (device, fixture) = fixture();
    let call = Call::new();
    for document in [&document, &partial] {
        let plan = compile(document, "east-a", &placement()).unwrap();
        let mut tx = device.workload(&plan, None).unwrap();
        tx.load(&call).unwrap();
        assert!(tx.preview().differences.iter().any(|difference| {
            matches!(&difference.proposed, bigip_control::Proposed::Pending(source)
                if document.deferred().contains(&**source))
        }));
        let problem = tx.commit(&call).unwrap_err();
        assert_eq!(problem.problem().code, "bigip.preview.pending");
    }
    assert_eq!(fixture.state().commits, 0);
    assert_eq!(device.claims(&[pool("/P/backend")]).unwrap(), [None]);

    let complete = partial
        .supply(&[("capacity.mode".to_owned(), "ratio-member".into())].into())
        .unwrap();
    let plan = compile(&complete, "east-a", &placement()).unwrap();
    let outcome = device
        .workload(&plan, Some("complete"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(outcome.is_committed());
    assert_eq!(fixture.state().pools["/P/backend"].mode, "ratio-member");
}

#[test]
fn a_deferred_input_on_one_authority_stops_the_whole_estate_stage() {
    let east = Fixture::with_pool("/P/shared", &[]);
    let west = Fixture::with_pool("/P/shared", &[]);
    let estate = Estate::new(estate_adaptor(&east, &west, Providers::in_memory()), vec![]);
    let text = DISTRIBUTED.replace(
        "load-balancing-mode: least-connections-member",
        "load-balancing-mode: {deferred: west.mode}",
    );
    let plan = compile_estate(&Document::parse(&text).unwrap(), &estate_placement()).unwrap();
    let mut stage = estate.transaction(
        "checkout",
        &Stage {
            name: "deferred".into(),
            devices: vec!["east-a".into(), "west-a".into()],
        },
    );
    stage.use_workload(&plan).unwrap();
    let problem = stage.commit(&Call::new()).unwrap_err();
    assert_eq!(problem.problem().code, "bigip.preview.pending");
    for device in [&east, &west] {
        assert!(!device.state().pools.contains_key("/P/checkout"));
    }
}

#[test]
fn deferred_inputs_refuse_links_secrets_and_structured_values() {
    let refused = |text: &str| {
        compile(&Document::parse(text).unwrap(), "east-a", &placement())
            .unwrap_err()
            .message
    };
    let link = PLACED.replace(
        "    uses:\n      default-pool: service",
        "    spec:\n      default-pool: {deferred: later}",
    );
    assert!(refused(&link).contains("no deferred input"));
    let secret = DEFERRED
        .replace("ltm/pool", "ltm/monitor/http")
        .replace("load-balancing-mode", "password");
    assert!(refused(&secret).contains("invalid secret field"));

    let document = Document::parse(DEFERRED).unwrap();
    let structured = serde_json::json!({"ref": "fixture-structured-value"});
    let problem = document
        .supply(&[("capacity.mode".to_owned(), structured)].into())
        .unwrap_err();
    assert!(!format!("{problem:?}").contains("fixture-structured-value"));
    let problem = document
        .supply(&[("other".to_owned(), "x".into())].into())
        .unwrap_err();
    assert!(problem.message.contains("no deferred input other"));
}

const BRIDGED: &str = r"
version: 1
application: checkout
owner: payments
dimensions:
  cohort: {values: [blue, green]}
components:
  answers:
    kind: gtm/pool/a
    role: west
    name: /P/answers
    spec: {ttl: 30}
    bridges:
      - {to: entry, through: gtm/server/virtual-servers, name: '/P/edge-{cohort}'}
  entry:
    kind: ltm/virtual
    role: east
    management: borrowed
    for_each: [cohort]
    name: '/P/listener-{cohort}'
  backend:
    kind: ltm/pool
    role: east
    name: /P/checkout
    spec: {load-balancing-mode: ratio-member}
";

/// A DNS authority with a pool whose members go through the entries of two
/// servers.
fn dns_fixture() -> Fixture {
    use bigip_transport_fixture::gtm;

    let device = Fixture::with_pool("/P/shared", &[]);
    let items = |kind: &str, names: &[String]| {
        serde_json::json!({"isSubcollection": true, "items": names
            .iter()
            .enumerate()
            .map(|(order, name)| {
                let mut item = serde_json::json!({"kind": kind, "name": name, "fullPath": name});
                if kind.contains(":members:") {
                    item["memberOrder"] = order.into();
                }
                item
            })
            .collect::<Vec<_>>()})
    };
    {
        let mut state = device.state();
        let mut add = |kind: &str, name: &str, fields: serde_json::Value| {
            state
                .gtm
                .entry(kind.into())
                .or_default()
                .insert(name.into(), gtm::object(kind, name, 100, &fields));
        };
        let mut members = Vec::new();
        for cohort in ["blue", "green"] {
            let (server, entry) = (format!("/P/edge-{cohort}"), format!("/P/listener-{cohort}"));
            members.push(format!("{server}:{entry}"));
            add(
                "gtm/server",
                &server,
                serde_json::json!({"virtualServersReference":
                    items("tm:gtm:server:virtual-servers:virtual-serversstate", &[entry])}),
            );
        }
        add(
            "gtm/pool/a",
            "/P/answers",
            serde_json::json!({"ttl": 60, "membersReference":
                items("tm:gtm:pool:a:members:membersstate", &members)}),
        );
    }
    device
}

fn bridged_stage(devices: [&str; 2]) -> Stage {
    Stage {
        name: "bridged".into(),
        devices: devices.map(str::to_owned).to_vec(),
    }
}

#[test]
fn a_cross_authority_bridge_resolves_each_aligned_target_and_orders_the_authorities() {
    let plans = compile_estate(&Document::parse(BRIDGED).unwrap(), &estate_placement()).unwrap();
    assert_eq!(plans["east-a"].bridges(), []);
    let bridges = plans["west-a"].bridges();
    assert_eq!(bridges.len(), 2);
    for (bridge, cohort) in bridges.iter().zip(["blue", "green"]) {
        assert_eq!(bridge.consumer, "answers");
        assert_eq!(bridge.provider, format!("entry{{cohort={cohort}}}"));
        assert_eq!(bridge.authority, "east-a");
        assert_eq!(
            bridge.target.name.as_deref().unwrap(),
            format!("/P/listener-{cohort}")
        );
        assert_eq!(
            bridge.through,
            bigip_control::ObjectRef::new("gtm/server", &format!("/P/edge-{cohort}")).part(
                "gtm/server/virtual-servers",
                &format!("/P/listener-{cohort}")
            )
        );
    }
    assert_eq!(authority_order(&plans).unwrap(), ["east-a", "west-a"]);

    let cyclic = BRIDGED.to_owned()
        + r"
  other-answers:
    kind: gtm/pool/a
    role: east
    name: /P/other
    bridges:
      - {to: other-entry, through: gtm/server/virtual-servers, name: /P/other}
  other-entry:
    kind: ltm/virtual
    role: west
    management: borrowed
    name: /P/other
";
    let plans = compile_estate(&Document::parse(&cyclic).unwrap(), &estate_placement()).unwrap();
    assert!(
        authority_order(&plans)
            .unwrap_err()
            .message
            .contains("cycle")
    );
}

#[test]
fn a_bridged_stage_recovers_and_writes_neither_the_entry_nor_the_member() {
    let journal = std::env::temp_dir().join(format!("bigip-native-bridge-{}", std::process::id()));
    std::fs::create_dir(&journal).unwrap();
    let east = Fixture::with_pool("/P/shared", &[]);
    for cohort in ["blue", "green"] {
        east.add_virtual(&format!("/P/listener-{cohort}"), &[]);
    }
    let west = dns_fixture();
    let plans = compile_estate(&Document::parse(BRIDGED).unwrap(), &estate_placement()).unwrap();
    let call = Call::new();
    {
        let adaptor = estate_adaptor(&east, &west, Providers::journal(&journal).unwrap());
        let estate = Estate::new(adaptor, vec![]);
        let mut wrong = estate.transaction("checkout", &bridged_stage(["west-a", "east-a"]));
        let problem = wrong.use_workload(&plans).unwrap_err();
        assert_eq!(problem.problem().code, "bigip.estate.violations");
        assert!(problem.problem().message.contains("put east-a before it"));

        let mut stage = estate.transaction("checkout", &bridged_stage(["east-a", "west-a"]));
        stage.use_workload(&plans).unwrap();
        let prepared = stage.prepare(&call).unwrap();
        east.fault_at(
            "PATCH",
            "/mgmt/tm/transaction/",
            bigip_transport_fixture::Point::AfterApply,
        );
        assert!(matches!(
            prepared.commit(&call),
            Err(bigip_control::Error::InDoubt(_))
        ));
        assert_eq!(west.state().gtm["gtm/pool/a"]["/P/answers"]["ttl"], 60);
    }
    let adaptor = estate_adaptor(&east, &west, Providers::journal(&journal).unwrap());
    let recovered = Estate::new(adaptor, vec![]).recover(&call).unwrap();
    assert_eq!(
        recovered[0].state,
        bigip_control::blocking::EstateState::Committed
    );
    assert_eq!(east.state().pools["/P/checkout"].mode, "ratio-member");
    let state = west.state();
    assert_eq!(state.gtm["gtm/pool/a"]["/P/answers"]["ttl"], 30);
    assert!(state.log.iter().all(|(method, path)| method == "GET"
        || !(path.contains("/gtm/server") || path.contains("/members"))));
    drop(state);
    std::fs::remove_dir_all(&journal).unwrap();
}

#[test]
fn an_absent_bridge_stops_the_stage_before_either_authority_writes() {
    let entry = "gtm server /P/edge-green virtual-servers /P/listener-green";
    let member = "gtm pool a /P/answers members /P/edge-green:/P/listener-green";
    for (kind, name, subcollection, missing) in [
        (
            "gtm/server",
            "/P/edge-green",
            Some("virtualServersReference"),
            entry,
        ),
        ("gtm/server", "/P/edge-green", None, entry),
        ("gtm/pool/a", "/P/answers", Some("membersReference"), member),
    ] {
        let east = Fixture::with_pool("/P/shared", &[]);
        for cohort in ["blue", "green"] {
            east.add_virtual(&format!("/P/listener-{cohort}"), &[]);
        }
        let west = dns_fixture();
        {
            let mut state = west.state();
            let objects = state.gtm.get_mut(kind).unwrap();
            if let Some(field) = subcollection {
                objects.get_mut(name).unwrap()[field]["items"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
            } else {
                objects.remove(name);
            }
        }
        let estate = Estate::new(estate_adaptor(&east, &west, Providers::in_memory()), vec![]);
        let plans =
            compile_estate(&Document::parse(BRIDGED).unwrap(), &estate_placement()).unwrap();
        let mut stage = estate.transaction("checkout", &bridged_stage(["east-a", "west-a"]));
        stage.use_workload(&plans).unwrap();
        let problem = stage.commit(&Call::new()).unwrap_err();
        assert_eq!(problem.problem().code, "bigip.preview.absent", "{problem}");
        assert_eq!(problem.problem().target.as_deref(), Some(missing));
        assert_only_reads(&[&east, &west]);
    }
}

fn assert_only_reads(devices: &[&Fixture]) {
    for device in devices {
        let state = device.state();
        let reads = |(method, text): &&(String, String)| {
            method == "GET" || method == "TMSH" && text.starts_with("cd / ; list ")
        };
        let writes: Vec<_> = state.log.iter().filter(|entry| !reads(entry)).collect();
        assert_eq!(writes, [] as [&(String, String); 0]);
    }
}

#[test]
fn an_unreachable_bridge_owner_stops_the_stage_before_either_authority_writes() {
    let east = Fixture::with_pool("/P/shared", &[]);
    for cohort in ["blue", "green"] {
        east.add_virtual(&format!("/P/listener-{cohort}"), &[]);
    }
    let west = dns_fixture();
    // More faults than the driver has attempts.
    for _ in 0..16 {
        west.fault_at(
            "GET",
            "/gtm/server/",
            bigip_transport_fixture::Point::BeforeSend,
        );
    }
    let estate = Estate::new(estate_adaptor(&east, &west, Providers::in_memory()), vec![]);
    let plans = compile_estate(&Document::parse(BRIDGED).unwrap(), &estate_placement()).unwrap();
    let mut stage = estate.transaction("checkout", &bridged_stage(["east-a", "west-a"]));
    stage.use_workload(&plans).unwrap();
    let problem = stage.commit(&Call::new()).unwrap_err();
    assert_eq!(problem.problem().class, Class::Unavailable, "{problem}");
    assert_only_reads(&[&east, &west]);
}

#[test]
fn a_bridge_refuses_other_kinds_shared_entries_and_unknown_targets() {
    for (before, after, expected) in [
        (
            "through: gtm/server/virtual-servers",
            "through: gtm/link",
            "no pack bridges",
        ),
        (
            "kind: gtm/pool/a\n    role: west\n    name: /P/answers\n    spec: {ttl: 30}",
            "kind: ltm/pool\n    role: west\n    name: /P/answers\n    spec: {load-balancing-mode: ratio-member}",
            "no pack bridges ltm/pool",
        ),
        ("to: entry", "to: absent", "unknown component absent"),
        ("to: entry", "to: backend", "is not a virtual server"),
        (
            "name: '/P/edge-{cohort}'}",
            "name: /P/edge, entry: /P/one}",
            "bridge of two targets",
        ),
        (
            "name: '/P/edge-{cohort}'}",
            "name: edge}",
            "explicit native partition paths",
        ),
    ] {
        let text = BRIDGED.replace(before, after);
        assert_ne!(text, BRIDGED);
        let problem =
            compile_estate(&Document::parse(&text).unwrap(), &estate_placement()).unwrap_err();
        assert!(problem.message.contains(expected), "{expected}: {problem}");
    }
}

/// The managed form of the bridges of `BRIDGED`, to one virtual server of the
/// workload.
const MANAGED_BRIDGE: &str = r"
version: 1
application: checkout
owner: payments
components:
  answers:
    kind: gtm/pool/a
    role: west
    name: /P/answers
    spec: {ttl: 30}
    bridges:
      - to: entry
        through: gtm/server/virtual-servers
        name: /P/edge-blue
        management: managed
        member: {ratio: 2}
  entry:
    kind: ltm/virtual
    role: east
    name: /P/listener-new
    spec: {destination: '/P/192.0.2.10:443'}
";

fn managed_bridge() -> Workload {
    let document = Document::parse(MANAGED_BRIDGE).unwrap();
    compile_estate(&document, &estate_placement()).unwrap()["west-a"].clone()
}

fn dns_device(west: &Fixture, providers: Providers) -> Device {
    estate_adaptor(&Fixture::with_pool("/P/shared", &[]), west, providers)
        .device("west-a")
        .unwrap()
}

/// The entries of the server and the members of the DNS pool.
fn dns_names(west: &Fixture) -> [Vec<String>; 2] {
    let state = west.state();
    let names = |kind: &str, name: &str, field: &str| {
        let items = state.gtm[kind][name][field]["items"].as_array().unwrap();
        let names = items.iter().map(|item| item["name"].as_str().unwrap());
        names.map(str::to_owned).collect()
    };
    [
        names("gtm/server", "/P/edge-blue", "virtualServersReference"),
        names("gtm/pool/a", "/P/answers", "membersReference"),
    ]
}

#[test]
fn a_managed_bridge_takes_the_destination_of_its_target_and_keeps_the_order() {
    let plan = managed_bridge();
    let [bridge] = plan.bridges() else {
        panic!("one bridge")
    };
    let [entry, member] = bridge.creates.as_ref().unwrap();
    let destination = "192.0.2.10:443".parse().unwrap();
    assert_eq!(entry["destination"], Value::Endpoint(destination));
    assert_eq!(member["ratio"], 2.into());
    let edits: Vec<_> = plan.edits().iter().map(|edit| edit.key().clone()).collect();
    let pool = bigip_control::ObjectRef::new("gtm/pool/a", "/P/answers");
    assert_eq!(edits, [bridge.through.clone(), pool, bridge.member.clone()]);
}

#[test]
fn a_bridge_refuses_fields_that_it_cannot_write() {
    let literal = "spec: {destination: '/P/192.0.2.10:443'}";
    for (before, after, expected) in [
        (
            "management: managed",
            "management: borrowed",
            "writes no fields",
        ),
        (
            "management: managed",
            "management: observe-only",
            "managed or borrowed",
        ),
        (
            "member: {ratio: 2}",
            "member: {weight: 2}",
            "no writable field weight",
        ),
        (
            "member: {ratio: 2}",
            "member: {ratio: heavy}",
            "needs a literal value",
        ),
        (literal, "spec: {description: none}", "needs a destination"),
        (
            literal,
            "spec: {destination: '/P/192.0.2.10%2:443'}",
            "needs a destination",
        ),
    ] {
        let text = MANAGED_BRIDGE.replace(before, after);
        assert_ne!(text, MANAGED_BRIDGE);
        let problem =
            compile_estate(&Document::parse(&text).unwrap(), &estate_placement()).unwrap_err();
        assert!(problem.message.contains(expected), "{expected}: {problem}");
    }
    let shared = MANAGED_BRIDGE.to_owned()
        + r"
  more-answers:
    kind: gtm/pool/a
    role: west
    name: /P/more
    bridges:
      - {to: entry, through: gtm/server/virtual-servers, name: /P/edge-blue, management: managed}
";
    let compile = |text: &str| compile_estate(&Document::parse(text).unwrap(), &estate_placement());
    let edits = compile(&shared).unwrap()["west-a"].edits().len();
    assert_eq!(edits, 5, "the two pools use one entry");
    let other = shared.replace(
        "name: /P/edge-blue, management: managed}",
        "name: /P/edge-blue, management: managed, spec: {destination: '192.0.2.11:443'}}",
    );
    let problem = compile(&other).unwrap_err();
    assert!(problem.message.contains("different fields"), "{problem}");
}

#[test]
fn a_managed_bridge_shows_each_entry_and_needs_a_qualified_device() {
    let west = dns_fixture();
    west.state().replies.insert(
        "/mgmt/tm/sys/version".into(),
        serde_json::json!({"entries": {"0": {"nestedStats": {"entries": {
            "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.9"}
        }}}}}),
    );
    let device = dns_device(&west, Providers::in_memory());
    let mut tx = device.workload(&managed_bridge(), Some("bridge")).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    let stored = preview.to_json();
    let shown: Vec<_> = stored["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            assert_eq!(entry["owner"], "payments");
            assert_eq!(entry["inverse"], "delete");
            entry["key"]["name"].as_str().unwrap()
        })
        .collect();
    assert_eq!(shown, ["/P/listener-new", "/P/edge-blue:/P/listener-new"]);
    let refused = tx.commit(&Call::new()).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.qualify.capability");
    assert_only_reads(&[&west]);
}

#[test]
fn a_managed_bridge_is_made_one_time_recovered_and_reverted() {
    let journal = std::env::temp_dir().join(format!("bigip-bridge-make-{}", std::process::id()));
    std::fs::create_dir(&journal).unwrap();
    let call = Call::new();
    let plan = managed_bridge();
    let west = dns_fixture();
    let before = dns_names(&west);
    let device = dns_device(&west, Providers::journal(&journal).unwrap());

    // The reply of the commit is lost, and the run settles by its fence.
    west.fault_at(
        "PATCH",
        "/mgmt/tm/transaction/",
        bigip_transport_fixture::Point::AfterApply,
    );
    let mut tx = device.workload(&plan, Some("bridge")).unwrap();
    assert!(matches!(
        tx.commit(&call),
        Err(bigip_control::Error::InDoubt(_))
    ));
    let run = tx.run().unwrap().id().to_owned();
    drop((tx, device));
    let shared = Fixture::with_pool("/P/shared", &[]);
    let reopened = estate_adaptor(&shared, &west, Providers::journal(&journal).unwrap());
    let device = reopened.device("west-a").unwrap();
    let mut competing = device.workload(&plan, Some("bridge-competing")).unwrap();
    let blocked = competing.commit(&call).unwrap_err();
    assert_eq!(blocked.problem().code, "bigip.ownership.active");
    let outcome = reopened.run(&run).unwrap().outcome(&call).unwrap();
    assert!(outcome.is_committed());
    let sent = |west: &Fixture| {
        let state = west.state();
        let posts = state.log.iter().filter(|(method, path)| {
            method == "POST" && (path.ends_with("/members") || path.ends_with("/virtual-servers"))
        });
        posts.count()
    };
    assert_eq!(sent(&west), 2);
    let entry = plan.bridges()[0].through.clone();
    let member = plan.bridges()[0].member.clone();
    let claims = device.claims(&[entry.clone(), member.clone()]).unwrap();
    for claim in claims {
        let claim = claim.unwrap();
        assert_eq!(claim.owner, "payments");
        assert_eq!(claim.creation.unwrap().run, outcome.run().id());
    }

    let repeat = device
        .workload(&plan, Some("bridge-again"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(!repeat.is_committed());
    assert_eq!(sent(&west), 2);

    // The same entry for another owner stops before a write.
    let text = MANAGED_BRIDGE.replace("owner: payments", "owner: search");
    let document = Document::parse(&text).unwrap();
    let other = compile_estate(&document, &estate_placement()).unwrap()["west-a"].clone();
    let refused = device
        .workload(&other, Some("bridge-other"))
        .unwrap()
        .commit(&call)
        .unwrap_err();
    assert_eq!(refused.problem().code, "bigip.ownership.other", "{refused}");

    assert!(outcome.revert(&call).unwrap().is_committed());
    assert_eq!(dns_names(&west), before);
    assert_eq!(west.state().gtm["gtm/pool/a"]["/P/answers"]["ttl"], 60);
    assert_eq!(device.claims(&[entry, member]).unwrap(), [None, None]);
    std::fs::remove_dir_all(&journal).unwrap();
}

/// The entry of the server and the member of the pool are in one transaction,
/// so a member that the device refuses leaves no entry and no claim.
#[test]
fn a_refused_member_leaves_no_entry_and_a_repeat_makes_both() {
    use bigip_transport_fixture::Point;
    let call = Call::new();
    let plan = managed_bridge();
    let keys = [
        plan.bridges()[0].through.clone(),
        plan.bridges()[0].member.clone(),
    ];
    for (method, path) in [
        ("POST", "/gtm/pool/a/~P~answers/members"),
        ("PATCH", "/mgmt/tm/transaction/"),
    ] {
        let west = dns_fixture();
        let before = dns_names(&west);
        let device = dns_device(&west, Providers::in_memory());
        west.fault_at(method, path, Point::Reply(400, "01070734:3: refused"));
        let mut tx = device.workload(&plan, Some("bridge")).unwrap();
        tx.load(&call).unwrap();
        let refused = tx.commit(&call).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.rest.400", "{refused:?}");
        assert_eq!(dns_names(&west), before);
        assert_eq!(device.claims(&keys).unwrap(), [None, None]);

        let repeat = device.workload(&plan, Some("bridge-again")).unwrap();
        assert!({ repeat }.commit(&call).unwrap().is_committed());
        let [entries, members] = dns_names(&west);
        assert!(entries.contains(&"/P/listener-new".to_owned()));
        assert!(members.contains(&"/P/edge-blue:/P/listener-new".to_owned()));
    }
}

const TABLE: &str = r"
version: 1
application: checkout
owner: payments
components:
  hosts:
    kind: ltm/data-group/internal
    role: edge
    name: /P/hosts
    spec:
      records: {api.example.net: v2, www.example.net: v1, plain.example.net: null}
      unlisted: preserve
";

#[test]
fn a_table_edits_only_the_records_that_it_lists() {
    let (device, fixture) = fixture();
    let records = [
        ("blocked.example.net", "operator"),
        ("www.example.net", "v0"),
    ];
    let records = records.map(|(name, data)| (name.to_owned(), data.to_owned()));
    fixture
        .state()
        .data_groups
        .insert("/P/hosts".into(), (records.into(), 100));
    let mut tx = device.workload(&workload(TABLE), Some("table")).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    let made: Vec<_> = preview
        .new_entries()
        .iter()
        .map(|e| e.key.name.clone())
        .collect();
    assert_eq!(
        made,
        [
            Some("api.example.net".into()),
            Some("plain.example.net".into())
        ]
    );
    // The fenced write has the whole table, with the record of the operator.
    let native = &preview.units[0].native;
    for text in ["blocked.example.net", "operator", "v2", "v1"] {
        assert!(native.contains(text), "{native}");
    }
    assert!(!native.contains("v0"), "{native}");
    assert_only_reads(&[&fixture]);

    let same = TABLE.replace(
        "api.example.net: v2, www.example.net: v1, plain.example.net: null",
        "www.example.net: v0",
    );
    let mut tx = device
        .workload(&workload(&same), Some("table-same"))
        .unwrap();
    tx.load(&Call::new()).unwrap();
    assert_eq!(tx.preview().units, []);
}

/// The document does not state the type of the group, so only the read shows that
/// the device adds a prefix to an address (LAB-124).
#[test]
fn a_record_of_an_address_group_needs_the_form_that_the_device_keeps() {
    let call = Call::new();
    let records = "{api.example.net: v2, www.example.net: v1, plain.example.net: null}";
    for (tmsh, name, form) in [
        (false, "203.0.113.7", Some("such as 203.0.113.7/32")),
        (true, "2001:db8::7", Some("such as 2001:db8::7/128")),
        (true, "2001:0DB8:0::9/128", Some("form 2001:db8::9/128")),
        (false, "2001:db8::9/128", None),
        (true, "203.0.113.7/32", None),
    ] {
        let (_, fixture) = fixture();
        let group = ("/P/hosts".to_owned(), ([].into(), 100));
        fixture.state().data_groups.extend([group]);
        fixture.state().address_groups.insert("/P/hosts".into());
        let plan = workload(&TABLE.replace(records, &format!("{{'{name}': v1}}")));
        let driver: bigip_control::blocking::Driver = if tmsh {
            TmshDriver::new(Connection::tmsh(fixture.clone())).into()
        } else {
            RestDriver::new(Connection::exchange(fixture.clone())).into()
        };
        let authority = plan.authority().to_owned();
        let adaptor =
            Adaptor::open([(authority.as_str(), driver)], Providers::in_memory()).unwrap();
        let device = adaptor.device(&authority).unwrap();
        let mut tx = device.workload(&plan, Some("addresses")).unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        let blocker = preview
            .blockers
            .iter()
            .find(|blocker| blocker.code == "bigip.preview.path");
        assert_eq!(blocker.is_some(), form.is_some(), "{name}");
        if let (Some(blocker), Some(form)) = (blocker, form) {
            assert!(blocker.message.contains(form), "{blocker}");
            tx.commit(&call).unwrap_err();
        }
    }
}

#[test]
fn a_table_refuses_records_that_it_cannot_keep_exactly() {
    for (before, after, expected) in [
        ("unlisted: preserve", "unlisted: remove", "only preserve"),
        (
            "plain.example.net: null",
            "plain.example.net: [a]",
            "one line of text",
        ),
        ("unlisted: preserve", "type: ip", "needs an IP address"),
        (
            "unlisted: preserve",
            "type: integer",
            "needs a whole number",
        ),
        (
            "records: {api.example.net: v2, www.example.net: v1, plain.example.net: null}",
            "",
            "states no table",
        ),
        (
            "kind: ltm/data-group/internal",
            "kind: ltm/data-group/external",
            "no writable catalogue field records",
        ),
    ] {
        let text = TABLE.replace(before, after);
        assert_ne!(text, TABLE);
        let document = Document::parse(&text).unwrap();
        let problem = compile(&document, "east-a", &placement()).unwrap_err();
        assert!(problem.message.contains(expected), "{expected}: {problem}");
    }
}

const WAF_BRIDGE: &str = r"
version: 1
application: checkout
owner: payments
components:
  listener:
    kind: ltm/virtual
    role: edge
    name: /P/listener
    spec: {description: protected}
    bridges:
      - {to: protection, through: ltm/policy/rules, name: /P/routing, entry: waf}
  protection:
    kind: asm/policy
    management: borrowed
    name: /P/protection
";

/// A virtual server with these policies and profiles, and an LTM policy with
/// one rule that enables this WAF policy.
fn protected(policies: &[&str], profiles: &[&str], waf: &str) -> (Device, Fixture) {
    let (device, fixture) = fixture();
    fixture.add_waf_policy_at("w1", "/P/protection", &serde_json::json!({}));
    fixture.add_ltm_policy("/P/routing", &[("waf", "0", waf)]);
    let items = |names: &[&str]| {
        let items: Vec<_> = names
            .iter()
            .map(|name| serde_json::json!({"name": name, "fullPath": name}))
            .collect();
        serde_json::json!({"link": "https://localhost/x", "isSubcollection": true, "items": items})
    };
    fixture.state().replies.insert(
        "/mgmt/tm/ltm/virtual/~P~listener".into(),
        serde_json::json!({
            "kind": "tm:ltm:virtual:virtualstate", "name": "listener", "partition": "P",
            "fullPath": "/P/listener", "generation": 7, "destination": "/P/192.0.2.10:443",
            "policiesReference": items(policies), "profilesReference": items(profiles),
        }),
    );
    (device, fixture)
}

#[test]
fn a_waf_policy_needs_its_rule_the_policy_and_the_web_security_profile() {
    let web = "/Common/websecurity";
    let ready: (&[&str], &[&str], &str) =
        (&["/P/routing"], &["/Common/http", web], "/P/protection");
    for ((policies, profiles, waf), missing) in [
        (ready, None),
        (
            (&["/P/routing-2"], ready.1, ready.2),
            Some("no policies /P/routing"),
        ),
        (
            (ready.0, &["/Common/http"], ready.2),
            Some("no profiles /Common/websecurity"),
        ),
        (
            (ready.0, ready.1, "/P/other"),
            Some("no policy /P/protection"),
        ),
    ] {
        let (device, fixture) = protected(policies, profiles, waf);
        let mut tx = device.workload(&workload(WAF_BRIDGE), Some("waf")).unwrap();
        tx.load(&Call::new()).unwrap();
        let blockers = tx.preview().blockers;
        match missing {
            None => assert_eq!(blockers, []),
            Some(text) => {
                assert_eq!(blockers.len(), 1, "{blockers:#?}");
                assert_eq!(blockers[0].code, "bigip.preview.absent");
                assert!(blockers[0].message.contains(text), "{}", blockers[0]);
            }
        }
        assert_only_reads(&[&fixture]);
    }
    let bridge = workload(WAF_BRIDGE).bridges()[0].clone();
    assert_eq!(bridge.target.name.as_deref(), Some("/P/protection"));
    assert_eq!(bridge.creates, None);
}

#[test]
fn a_waf_bridge_refuses_what_it_cannot_write() {
    for (before, after, expected) in [
        (
            "entry: waf}",
            "entry: waf, management: observe-only}",
            "managed or borrowed",
        ),
        (
            "entry: waf}",
            "entry: waf, spec: {ordinal: 1}}",
            "writes no fields",
        ),
        (
            "entry: waf}",
            "entry: waf, management: managed}",
            "needs its ordinal",
        ),
        (
            "entry: waf}",
            "entry: waf, management: managed, member: {ordinal: 1}}",
            "has no fields",
        ),
        (
            "entry: waf}",
            "entry: waf, management: managed, spec: {ordinal: 1, actions: [asm disable]}}",
            "gets its asm action from the bridge",
        ),
        (", entry: waf}", "}", "needs the rule"),
        ("kind: asm/policy", "kind: ltm/pool", "is not a WAF policy"),
        (
            "name: /P/routing",
            "name: routing",
            "explicit native partition paths",
        ),
    ] {
        let text = WAF_BRIDGE.replace(before, after);
        assert_ne!(text, WAF_BRIDGE);
        let document = Document::parse(&text).unwrap();
        let problem = compile(&document, "east-a", &placement()).unwrap_err();
        assert!(problem.message.contains(expected), "{expected}: {problem}");
    }
}

fn managed_waf(spec: &str) -> Workload {
    workload(&WAF_BRIDGE.replace(
        "entry: waf}",
        &format!("entry: waf, management: managed, spec: {spec}}}"),
    ))
}

#[test]
fn a_managed_waf_bridge_gives_the_rule_the_profile_and_the_policy() {
    let plan = managed_waf("{ordinal: 1, actions: [forward select pool /P/web]}");
    let ensured: Vec<_> = plan
        .edits()
        .iter()
        .filter_map(|edit| match edit {
            Edit::Ensure { key, fields } => Some((key.to_string(), fields.get("actions"))),
            _ => None,
        })
        .collect();
    assert_eq!(ensured.len(), 3, "{ensured:?}");
    let actions = "asm enable policy /P/protection\nforward select pool /P/web";
    assert_eq!(ensured[0].1, Some(&actions.into()));
    assert!(ensured[1].0.contains("/Common/websecurity"));
    assert!(ensured[2].0.contains("/P/routing"));

    // All of them are present with other fields, so only the rule is wrong.
    let (device, _) = protected(
        &["/P/routing"],
        &["/Common/http", "/Common/websecurity"],
        "/P/protection",
    );
    let load = |plan: &Workload| {
        let mut tx = device.workload(plan, Some("waf")).unwrap();
        tx.load(&Call::new()).unwrap();
        tx.preview().blockers
    };
    let blockers = load(&plan);
    assert_ne!(blockers, []);
    assert!(
        blockers
            .iter()
            .all(|one| one.code == "bigip.preview.exists"),
        "{blockers:?}"
    );
    assert_eq!(load(&managed_waf("{ordinal: 0}")), []);

    let (device, _) = protected(&[], &["/Common/http"], "/P/other");
    let mut tx = device
        .workload(
            &workload(&WAF_BRIDGE.replace(
                "entry: waf}",
                "entry: shop, management: managed, spec: {ordinal: 1, conditions: ['http-uri path starts-with values { /shop }']}}",
            )),
            Some("waf"),
        )
        .unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    assert_eq!(preview.to_json()["entries"].as_array().unwrap().len(), 3);
}

/// The web security profile that the bridge adds needs an HTTP profile.
#[test]
fn a_managed_waf_bridge_says_that_an_http_profile_is_missing() {
    let shown = |exists: bool, profiles: &str| {
        let text = WAF_BRIDGE
            .replace(
                "entry: waf}",
                "entry: shop, management: managed, spec: {ordinal: 1}}",
            )
            .replace(
                "{description: protected}",
                &format!("{{destination: '192.0.2.10:443'{profiles}}}"),
            );
        let (device, fixture) = fixture();
        fixture.add_waf_policy_at("w1", "/P/protection", &serde_json::json!({}));
        fixture.add_ltm_policy("/P/routing", &[("rest", "5", "/P/protection")]);
        if exists {
            fixture.add_listener("/P/listener", "192.0.2.10:443");
            let before = vec!["/Common/tcp".to_owned(), "/Common/http".to_owned()];
            let mut state = fixture.state();
            state.virtuals.insert("/P/listener".into(), before);
        }
        let mut tx = device.workload(&workload(&text), Some("waf")).unwrap();
        tx.load(&Call::new()).unwrap();
        let blockers = tx.preview().blockers;
        blockers
            .iter()
            .any(|one| one.message.contains("needs an HTTP profile"))
    };
    assert!(shown(false, ""));
    assert!(shown(
        false,
        ", profiles: {/Common/tcp: {}, /Common/clientssl: {}}"
    ));
    assert!(!shown(
        false,
        ", profiles: {/Common/tcp: {}, /Common/http: {}}"
    ));
    // The name does not say what type it is.
    assert!(!shown(false, ", profiles: {/P/shop: {}}"));
    // An existing virtual server has it already.
    assert!(!shown(true, ""));
}

/// The policy goes before the rule that the bridge puts in it.
#[test]
fn a_managed_waf_bridge_takes_a_policy_of_the_document() {
    let text = WAF_BRIDGE
        .replace(
            "entry: waf}",
            "entry: shop, management: managed, spec: {ordinal: 1}}",
        )
        .replace(
            "{description: protected}",
            "{description: protected, profiles: {/Common/http: {}}}",
        )
        + "  z-routing: {kind: ltm/policy, role: edge, name: /P/routing, spec: {strategy: /Common/first-match}}\n";
    let (device, fixture) = fixture();
    fixture.add_waf_policy_at("w1", "/P/protection", &serde_json::json!({}));
    let mut tx = device.workload(&workload(&text), Some("waf")).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    assert!(preview.units[0].footprint.contains("/P/routing"));
    let native = &preview.units[0].native;
    assert!(native.contains(r#""policy":"/P/protection""#), "{native}");
}

#[test]
fn a_managed_waf_bridge_is_made_one_time_and_reverted() {
    let call = Call::new();
    let (device, fixture) = fixture();
    fixture.add_waf_policy_at("w1", "/P/protection", &serde_json::json!({}));
    fixture.add_ltm_policy("/P/routing", &[("rest", "5", "/P/protection")]);
    let shop = "{ordinal: 1, conditions: ['http-uri path starts-with values { /shop }']}";
    let text = WAF_BRIDGE
        .replace(
            "entry: waf}",
            &format!("entry: shop, management: managed, spec: {shop}}}"),
        )
        .replace(
            "{description: protected}",
            "{destination: '192.0.2.10:443', profiles: {/Common/http: {}}}",
        );
    let plan = workload(&text);
    let rules = || {
        let state = fixture.state();
        assert!(!state.ltm_policies.contains_key("/P/Drafts/routing"));
        let rules = state.ltm_policies["/P/routing"]["rulesReference"]["items"].clone();
        let names = rules.as_array().unwrap().iter();
        names
            .map(|rule| rule["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let made = device
        .workload(&plan, Some("waf"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(made.is_committed());
    assert_eq!(rules(), ["rest", "shop"]);
    let profiles = fixture.virtual_profiles("/P/listener");
    assert!(profiles.contains(&"/Common/websecurity".to_owned()));
    assert!(profiles.contains(&"/P/ASM_protection".to_owned()));
    let bridge = &plan.bridges()[0];
    let keys = [bridge.through.clone(), bridge.member.clone()];
    for claim in device.claims(&keys).unwrap() {
        assert_eq!(claim.unwrap().owner, "payments");
    }
    let again = device
        .workload(&plan, Some("waf-again"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(!again.is_committed());

    let other = workload(&text.replace("owner: payments", "owner: search"));
    let mut other = device.workload(&other, Some("waf-other")).unwrap();
    let refused = other.commit(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.ownership.other");

    assert!(made.revert(&call).unwrap().is_committed());
    assert_eq!(rules(), ["rest"]);
    assert!(!fixture.state().virtuals.contains_key("/P/listener"));
    assert_eq!(device.claims(&keys).unwrap(), [None, None]);
}

/// BIG-IP keeps the web security profile after a detach, so the revert removes it,
/// and only if the run added it. The profile of the WAF policy goes by itself.
#[test]
fn a_managed_waf_bridge_gives_an_existing_virtual_server_back() {
    let call = Call::new();
    let web = "/Common/websecurity";
    for before in [
        &["/Common/tcp", "/Common/http"][..],
        &["/Common/tcp", "/Common/http", web],
    ] {
        let (device, fixture) = fixture();
        fixture.add_waf_policy_at("w1", "/P/protection", &serde_json::json!({}));
        fixture.add_ltm_policy("/P/routing", &[("rest", "5", "/P/protection")]);
        fixture.add_listener("/P/listener", "192.0.2.10:443");
        fixture.state().virtuals.insert(
            "/P/listener".into(),
            before.iter().map(|&one| one.into()).collect(),
        );
        let plan = workload(
            &WAF_BRIDGE
                .replace(
                    "entry: waf}",
                    "entry: shop, management: managed, spec: {ordinal: 1}}",
                )
                .replace(
                    "{description: protected}",
                    "{destination: '192.0.2.10:443'}",
                ),
        );
        let commit = |id: &str| {
            let mut tx = device.workload(&plan, Some(id)).unwrap();
            tx.commit(&call).unwrap()
        };
        let made = commit("waf");
        assert!(made.is_committed());
        let mut with = fixture.virtual_profiles("/P/listener");
        with.sort();
        assert_eq!(
            with,
            ["/Common/http", "/Common/tcp", web, "/P/ASM_protection"]
        );
        assert!(!commit("waf-again").is_committed());

        assert!(made.revert(&call).unwrap().is_committed());
        assert_eq!(fixture.virtual_profiles("/P/listener"), before);
        let state = fixture.state();
        let attached = &state.virtual_fields["/P/listener"]["policiesReference"]["items"];
        assert_eq!(attached, &serde_json::json!([]));
    }
}

/// BIG-IP publishes a policy for a WAF policy only with an asm action in each rule
/// and with a rule for the rest of the traffic.
#[test]
fn a_waf_rule_needs_the_other_rules_to_name_asm() {
    let blockers = |rules: &str| {
        let (device, _) = fixture();
        let text = format!(
            "version: 1\napplication: checkout\nowner: payments\ncomponents:\n  routing:\n    kind: ltm/policy\n    role: edge\n    name: /P/routing\n    spec:\n      strategy: /Common/first-match\n      rules: {rules}\n"
        );
        let mut tx = device.workload(&workload(&text), Some("waf")).unwrap();
        tx.load(&Call::new()).unwrap();
        let all = tx.preview().blockers;
        all.into_iter()
            .filter(|one| one.message.contains("publishes it only if"))
            .map(|one| one.message.clone())
            .collect::<Vec<_>>()
    };
    let shop = "conditions: ['http-uri path starts-with values { /shop }']";
    let waf = "asm enable policy /Common/waf";
    let found = blockers(&format!(
        "{{shop: {{ordinal: 1, {shop}, actions: [{waf}]}}, rest: {{ordinal: 2, actions: [forward select pool /P/web]}}}}"
    ));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("each rule has an asm action"));
    let found = blockers(&format!(
        "{{shop: {{ordinal: 1, {shop}, actions: [{waf}]}}}}"
    ));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("one rule has no conditions"));
    let found = blockers(&format!(
        "{{shop: {{ordinal: 1, {shop}, actions: [{waf}]}}, rest: {{ordinal: 2, actions: [asm disable]}}}}"
    ));
    assert_eq!(found, Vec::<String>::new());
}

const MONITORED: &str = r"
version: 1
application: checkout
owner: payments
components:
  backend:
    kind: ltm/pool
    role: edge
    name: /P/backend
    uses: {monitor: [web, port]}
  web:
    kind: ltm/monitor/http
    role: edge
    name: /P/web
    spec: {interval: 5}
  port:
    kind: ltm/monitor/tcp
    management: borrowed
    name: /Common/tcp
";

#[test]
fn a_pool_needs_all_the_monitors_that_it_uses() {
    let monitor = |text: &str| {
        let plan = workload(text);
        let pool = plan.edits().iter().position(
            |edit| matches!(edit, Edit::Converge { key, .. } if key.kind.path() == "ltm/pool"),
        );
        let web = plan.edits().iter().position(|edit| {
            matches!(edit, Edit::Converge { key, .. } if key.kind.path() == "ltm/monitor/http")
        });
        assert!(web < pool, "a monitor goes before its pool");
        let Edit::Converge { desired, .. } = &plan.edits()[pool.unwrap()] else {
            unreachable!()
        };
        desired["monitor"].clone()
    };
    let is = |text: &str| bigip_planner::Desired::Value(text.into());
    assert_eq!(monitor(MONITORED), is("/P/web and /Common/tcp"));
    let one = MONITORED.replace("[web, port]", "web");
    assert_eq!(monitor(&one), is("/P/web"));
    let spec = MONITORED.replace(
        "uses: {monitor: [web, port]}",
        "spec: {monitor: [{ref: web}, {ref: port}]}",
    );
    assert_eq!(monitor(&spec), is("/P/web and /Common/tcp"));
}

#[test]
fn a_pool_with_the_same_monitors_in_another_order_does_not_change() {
    let (device, fixture) = fixture();
    fixture.add_monitor("/P/web", 5);
    let reply = |monitor: &str| {
        serde_json::json!({
            "kind": "tm:ltm:pool:poolstate", "name": "backend", "partition": "P",
            "fullPath": "/P/backend", "generation": 7, "monitor": monitor,
            "membersReference": {"isSubcollection": true, "items": []},
        })
    };
    fixture.state().replies.insert(
        "/mgmt/tm/ltm/monitor/tcp/~Common~tcp".into(),
        serde_json::json!({
            "kind": "tm:ltm:monitor:tcp:tcpstate", "name": "tcp", "partition": "Common",
            "fullPath": "/Common/tcp", "generation": 1,
        }),
    );
    for (now, changes) in [
        ("/Common/tcp and /P/web", 0),
        ("/P/web", 1),
        ("min 1 of { /P/web /Common/tcp }", 1),
    ] {
        fixture
            .state()
            .replies
            .insert("/mgmt/tm/ltm/pool/~P~backend".into(), reply(now));
        let mut tx = device.workload(&workload(MONITORED), Some("pool")).unwrap();
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.blockers, []);
        assert_eq!(preview.units.len(), changes, "{now}");
    }
}

#[test]
fn a_rule_of_some_monitors_is_refused() {
    let uses = "uses: {monitor: [web, port]}";
    for (after, expected) in [
        ("spec: {monitor: 1}", "at least N monitors"),
        (
            "spec: {monitor: 'min 1 of { /P/web /Common/tcp }'}",
            "at least N monitors",
        ),
        (
            "spec: {monitor: {at-least: 1, of: [web, port]}}",
            "at least N monitors",
        ),
        (
            "uses: {monitor: {at-least: 1, of: [web, port]}}",
            "a list means all of them",
        ),
        ("uses: {monitor: backend}", "wrong kind"),
        ("spec: {monitor: {deferred: health}}", "deferred"),
    ] {
        let text = MONITORED.replace(uses, after);
        assert_ne!(text, MONITORED);
        let problem = Document::parse(&text)
            .and_then(|document| compile(&document, "east-a", &placement()))
            .unwrap_err();
        assert!(problem.message.contains(expected), "{expected}: {problem}");
    }
}

const MEMBERS: &str = r"
version: 1
application: checkout
owner: payments
components:
  backend:
    kind: ltm/pool
    role: edge
    name: /P/backend
    spec:
      members:
        /P/app-1:443: {ratio: 3}
        /P/app-3:443: {address: 192.0.2.13, ratio: 2}
";

#[test]
fn a_pool_edits_only_the_members_that_it_lists_and_shows_the_others() {
    let (device, fixture) = fixture();
    let member = |name: &str, address: &str| {
        serde_json::json!({
            "kind": "tm:ltm:pool:members:membersstate", "name": format!("{name}:443"),
            "partition": "P", "fullPath": format!("/P/{name}:443"), "generation": 7,
            "address": address, "ratio": 1,
        })
    };
    fixture.state().replies.insert(
        "/mgmt/tm/ltm/pool/~P~backend".into(),
        serde_json::json!({
            "kind": "tm:ltm:pool:poolstate", "name": "backend", "partition": "P",
            "fullPath": "/P/backend", "generation": 7,
            "membersReference": {"isSubcollection": true, "items": [
                member("app-1", "192.0.2.11"), member("app-2", "192.0.2.12"),
            ]},
        }),
    );
    let mut tx = device.workload(&workload(MEMBERS), Some("pool")).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    let names = |keys: Vec<&bigip_control::ObjectRef>| -> Vec<String> {
        let names = keys.into_iter().map(|key| key.name.as_deref().unwrap());
        names.map(str::to_owned).collect()
    };
    let made = preview
        .new_entries()
        .iter()
        .map(|entry| entry.key)
        .collect();
    assert_eq!(names(made), ["/P/app-3:443"]);
    assert_eq!(names(preview.preserved.iter().collect()), ["/P/app-2:443"]);
    assert_eq!(preview.to_json()["preserved"][0]["name"], "/P/app-2:443");
    let changed = preview
        .differences
        .iter()
        .any(|one| one.key.name.as_deref() == Some("/P/app-1:443"));
    assert!(changed, "{:?}", preview.differences);
    assert!(!preview.units[0].native.contains("app-2"));
    let refused = tx.commit(&Call::new()).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.qualify.capability");
    assert_only_reads(&[&fixture]);
}

/// The device writes the port of a member as a number, and reads `0443` as port
/// 291, so the entry would never be found again (LAB-124).
#[test]
fn a_name_and_a_value_need_the_form_of_the_device_and_nothing_is_sent() {
    let call = Call::new();
    let fixture = Fixture::with_pool("/P/pool", &[("/P/2001:0DB8::1.443", 1)]);
    fixture.add_listener("/P/listener", "192.0.2.10:443");
    let rest = RestDriver::new(Connection::exchange(fixture.clone()));
    let tmsh = TmshDriver::new(Connection::tmsh(fixture.clone()));
    let adaptor = Adaptor::open(
        [
            ("rest", bigip_control::blocking::Driver::from(rest)),
            ("tmsh", tmsh.into()),
        ],
        Providers::in_memory(),
    )
    .unwrap();
    let pool = ObjectRef::new("ltm/pool", "/P/pool");
    let add = |name: &str| Edit::Add {
        key: pool.clone().part("ltm/pool/members", name),
        fields: [("address".into(), "192.0.2.61".into())].into(),
    };
    let listener = |field: &str, value: &str| Edit::Set {
        key: ObjectRef::new("ltm/virtual", "/P/listener"),
        path: bigip_control::FieldPath(vec![field.into()]),
        value: value.into(),
    };
    for authority in ["rest", "tmsh"] {
        let device = adaptor.device(authority).unwrap();
        for (edit, form) in [
            (add("/P/web1:https"), "the form /P/web1:443"),
            (add("/P/web1:0443"), "the form /P/web1:443"),
            (add("/P/web1:any"), "the form /P/web1:0"),
            (add("/P/2001:db8::1.443"), "/P/2001:0DB8::1.443"),
            (
                listener("destination", "192.0.2.11:0443"),
                "the form 192.0.2.11:443",
            ),
            (listener("source", "192.0.2.1"), "the form 192.0.2.1/32"),
            (
                listener("source", "2001:0DB8::1"),
                "the form 2001:db8::1/128",
            ),
        ] {
            let mut tx = device.transaction(None);
            tx.push(edit);
            tx.load(&call).unwrap();
            let preview = tx.preview();
            let found = preview
                .blockers
                .iter()
                .any(|b| b.code == "bigip.preview.path" && b.message.contains(form));
            assert!(found, "{authority} {form}: {:?}", preview.blockers);
            tx.commit(&call).unwrap_err();
        }
        let mut tx = device.transaction(None);
        tx.push(add("/P/2001:0DB8::2.443"));
        tx.load(&call).unwrap();
        assert_eq!(tx.preview().blockers, [], "{authority}");
    }
    assert_only_reads(&[&fixture]);
}

#[test]
fn a_document_can_give_the_port_of_a_destination_as_a_service() {
    let edits = |port: &str| {
        let spec = format!("{{destination: '192.0.2.10:{port}'}}");
        let text = WAF_BRIDGE.replace("{description: protected}", &spec);
        format!("{:?}", workload(&text).edits())
    };
    assert_eq!(edits("https"), edits("443"));
    assert_ne!(edits("https"), edits("80"));
}

const DNS_ENTRIES: &str = r"
version: 1
application: checkout
owner: payments
components:
  a-name:
    kind: gtm/wideip/a
    role: west
    name: /P/www.example.net
    uses: {pools: [z-answers, more]}
    spec:
      pools:
        /P/answers-new: {ratio: 4}
  more:
    kind: gtm/pool/a
    role: west
    name: /P/more
    spec: {ttl: 30}
  z-answers:
    kind: gtm/pool/a
    role: west
    name: /P/answers-new
    spec:
      members:
        /Common/edge-new:/P/listener: {ratio: 2}
        /Common/edge-new:spare: null
  z-edge:
    kind: gtm/server
    role: west
    name: /Common/edge-new
    spec:
      devices:
        edge-1: {addresses: [192.0.2.1, '2001:DB8:0::1']}
        edge-2: {addresses: 192.0.2.2, description: spare}
      virtual-servers:
        /P/listener: {destination: '192.0.2.10:443'}
        spare: {destination: '192.0.2.11:443'}
";

fn on_west(text: &str) -> Result<Workload, bigip_control::Problem> {
    let placement = [("west".into(), "west-a".into())].into();
    compile(&Document::parse(text)?, "west-a", &placement)
}

#[test]
fn a_document_makes_dns_objects_with_their_entries_in_order() {
    let plan = on_west(DNS_ENTRIES).unwrap();
    let keys: Vec<_> = plan
        .edits()
        .iter()
        .map(|edit| (edit.key().kind.path(), edit.key().name.as_deref().unwrap()))
        .collect();
    let place = |kind: &str, name: &str| {
        let found = keys.iter().position(|key| *key == (kind.to_owned(), name));
        found.unwrap_or_else(|| panic!("{kind} {name} in {keys:?}"))
    };
    let server = place("gtm/server/virtual-servers", "spare");
    let member = place("gtm/pool/a/members", "/Common/edge-new:/P/listener");
    let first = place("gtm/wideip/a/pools", "/P/answers-new");
    let second = place("gtm/wideip/a/pools", "/P/more");
    let edge = place("gtm/server/devices", "edge-1");
    assert!(
        edge < server && server < member && member < first && first < second,
        "{keys:?}"
    );
    assert!(place("gtm/pool/a", "/P/more") < first);
    let Edit::Converge { desired, .. } = &plan.edits()[first] else {
        panic!("a pool of the wide IP")
    };
    assert_eq!(desired["ratio"], bigip_planner::Desired::Value(4.into()));

    let Edit::Converge { desired, .. } = &plan.edits()[edge] else {
        panic!("a device of the server")
    };
    let addresses = bigip_planner::Desired::Value("192.0.2.1 2001:db8::1".into());
    assert_eq!(desired["addresses"], addresses);

    let west = dns_fixture();
    let device = dns_device(&west, Providers::in_memory());
    let mut tx = device.workload(&plan, Some("dns")).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    assert_eq!(preview.preserved, []);
    assert_only_reads(&[&west]);
}

#[test]
fn a_new_dns_server_needs_common_and_a_device_with_an_address() {
    let blockers = |before: &str, after: &str| -> Vec<String> {
        let text = DNS_ENTRIES.replace(before, after);
        assert_ne!(text, DNS_ENTRIES);
        let west = dns_fixture();
        let device = dns_device(&west, Providers::in_memory());
        let mut tx = device
            .workload(&on_west(&text).unwrap(), Some("dns"))
            .unwrap();
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        let found = preview.blockers.iter();
        let found = found.filter(|one| one.code != "bigip.qualify.capability");
        let found = found.map(|one| format!("{} {}", one.code, one.message));
        let found = found.collect();
        assert_only_reads(&[&west]);
        found
    };
    let found = blockers("/Common/edge-new", "/P/edge-new");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("bigip.preview.path"), "{found:?}");
    assert!(found[0].contains("is not in /Common"), "{found:?}");
    let devices = &DNS_ENTRIES[DNS_ENTRIES.find("      devices:").unwrap()..];
    let devices = &devices[..devices.find("      virtual-servers:").unwrap()];
    for without in ["", "      devices: {edge-1: null}\n"] {
        let found = blockers(devices, without);
        assert!(
            found
                .iter()
                .any(|one| one.contains("needs an entry in devices")),
            "{found:?}"
        );
    }
}

#[test]
#[ignore = "needs BIGIP_PRIVATE_CATALOGUE with create and delete on route:rest-object:1, and add-part, remove-part and set-member-field on route:rest-part:1, of gtm/server, gtm/pool/a and gtm/wideip/a"]
fn a_new_dns_server_commits_and_a_revert_needs_no_acceptance() {
    let call = Call::new();
    let west = dns_fixture();
    let device = dns_device(&west, Providers::in_memory());
    let plan = on_west(DNS_ENTRIES).unwrap();
    let made = device
        .workload(&plan, Some("dns"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(made.is_committed());
    let server = west.state().gtm["gtm/server"]["/Common/edge-new"].clone();
    let devices = &server["devicesReference"]["items"];
    assert_eq!(devices[0]["name"], "edge-1");
    assert_eq!(
        devices[0]["addresses"],
        serde_json::json!([{"name": "192.0.2.1"}, {"name": "2001:db8::1"}])
    );
    let mut again = device.workload(&plan, Some("dns-again")).unwrap();
    again.load(&call).unwrap();
    assert_eq!(again.preview().blockers, []);
    assert_eq!(again.preview().units, []);

    let moved = on_west(&DNS_ENTRIES.replace("addresses: 192.0.2.2", "addresses: 192.0.2.3"));
    let moved = device
        .workload(&moved.unwrap(), Some("dns-move"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(moved.is_committed());
    let address = |west: &Fixture| {
        let server = &west.state().gtm["gtm/server"]["/Common/edge-new"];
        server["devicesReference"]["items"][1]["addresses"][0]["name"].clone()
    };
    assert_eq!(address(&west), "192.0.2.3");
    assert!(moved.revert(&call).unwrap().is_committed());
    assert_eq!(address(&west), "192.0.2.2");

    assert!(made.revert(&call).unwrap().is_committed());
    let state = west.state();
    assert!(!state.gtm["gtm/server"].contains_key("/Common/edge-new"));
    assert!(!state.gtm["gtm/pool/a"].contains_key("/P/answers-new"));
}

#[test]
fn a_table_and_a_managed_bridge_cannot_name_the_same_entry() {
    let table = "    spec: {ttl: 30}";
    let member = MANAGED_BRIDGE.replace(
        table,
        "    spec: {ttl: 30, members: {'/P/edge-blue:/P/listener-new': {ratio: 3}}}",
    );
    let server = MANAGED_BRIDGE.to_owned()
        + r"
  edge:
    kind: gtm/server
    role: west
    name: /P/edge-blue
    spec: {virtual-servers: {/P/listener-new: {destination: '192.0.2.10:443'}}}
";
    let apart = MANAGED_BRIDGE.replace(
        table,
        "    spec: {ttl: 30, members: {'/P/edge-blue:/P/listener-blue': {ratio: 3}}}",
    );
    let compile = |text: &str| compile_estate(&Document::parse(text).unwrap(), &estate_placement());
    for text in [member, server] {
        assert_ne!(text, MANAGED_BRIDGE);
        let problem = compile(&text).unwrap_err();
        assert!(problem.message.contains("in a managed bridge"), "{problem}");
    }
    assert!(compile(&apart).is_ok());
}

#[test]
fn a_table_of_entries_refuses_what_it_cannot_name_or_write() {
    for (before, after, expected) in [
        ("/P/app-1:443: {", "/P/app-1: {", "such as /P/node:443"),
        ("/P/app-1:443: {", "app-1:443: {", "such as /P/node:443"),
        ("{ratio: 3}", "{weight: 3}", "no writable field weight"),
        ("{ratio: 3}", "{node: /P/x}", "no writable field node"),
        ("{ratio: 3}", "{ratio: heavy}", "needs a literal value"),
        ("{ratio: 3}", "{monitor: 1}", "needs a literal value"),
        ("{ratio: 3}", "3", "needs a map of fields"),
        (
            "      members:",
            "      unlisted: remove\n      members:",
            "only preserve",
        ),
    ] {
        let text = MEMBERS.replace(before, after);
        assert_ne!(text, MEMBERS);
        let problem = compile(&Document::parse(&text).unwrap(), "east-a", &placement());
        let problem = problem.unwrap_err();
        assert!(problem.message.contains(expected), "{expected}: {problem}");
    }
    for (before, after, expected) in [
        ("[z-answers, more]", "[z-edge]", "wrong kind"),
        (
            "/Common/edge-new:spare: null",
            "/Common/edge-new: null",
            "such as /P/server:/P/virtual",
        ),
        (
            "addresses: 192.0.2.2",
            "addresses: edge.example.net",
            "needs an IP address",
        ),
        (
            "addresses: 192.0.2.2",
            "addresses: []",
            "needs an IP address",
        ),
        ("edge-2: {", "/P/edge-2: {", "such as edge-1"),
        (
            "/P/answers-new: {ratio: 4}",
            "answers: {ratio: 4}",
            "/P/pool",
        ),
    ] {
        let text = DNS_ENTRIES.replace(before, after);
        assert_ne!(text, DNS_ENTRIES);
        let problem = on_west(&text).unwrap_err();
        assert!(problem.message.contains(expected), "{expected}: {problem}");
    }
}

#[test]
fn a_listed_member_is_made_one_time_and_a_revert_keeps_the_others() {
    let call = Call::new();
    let west = dns_fixture();
    let before = dns_names(&west);
    let device = dns_device(&west, Providers::in_memory());
    let plan = on_west(
        r"
version: 1
application: checkout
owner: payments
components:
  answers:
    kind: gtm/pool/a
    role: west
    name: /P/answers
    spec: {members: {/P/edge-blue:spare: null}}
  edge:
    kind: gtm/server
    role: west
    name: /P/edge-blue
    spec: {virtual-servers: {spare: {destination: '192.0.2.11:443'}}}
",
    )
    .unwrap();
    let made = device
        .workload(&plan, Some("table"))
        .unwrap()
        .commit(&call)
        .unwrap();
    assert!(made.is_committed());
    let [entries, members] = dns_names(&west);
    assert_eq!(entries, ["/P/listener-blue", "spare"]);
    assert_eq!(members.last().unwrap(), "/P/edge-blue:spare");
    assert_eq!(members.len(), before[1].len() + 1);
    let mut again = device.workload(&plan, Some("table-again")).unwrap();
    again.load(&call).unwrap();
    assert_eq!(again.preview().units, []);
    assert_eq!(again.preview().preserved.len(), before[1].len() + 1);
    assert!(made.revert(&call).unwrap().is_committed());
    assert_eq!(dns_names(&west), before);
}

const HTTPS_APPLICATION: &str = r"
version: 1
application: shop
owner: web-team
components:
  health:
    kind: ltm/monitor/tcp
    role: edge
    name: /P/shop-health
    spec: {interval: 5, timeout: 16}
  backend:
    kind: ltm/pool
    role: edge
    name: /P/shop-pool
    uses: {monitor: health}
  web:
    kind: ltm/profile/http
    role: edge
    name: /P/shop-http
    spec: {insert-xforwarded-for: enabled}
  tls:
    kind: ltm/profile/client-ssl
    role: edge
    name: /P/shop-tls
  redirect:
    kind: ltm/rule
    role: edge
    name: /P/shop-rule
    spec:
      code: |
        when HTTP_REQUEST {
          HTTP::header insert X-Shop 1
        }
  listener:
    kind: ltm/virtual
    role: edge
    name: /P/shop
    spec:
      destination: /P/192.0.2.10:443
      ip-protocol: tcp
      snat: automap
      profiles: {/Common/websocket: {context: all}}
    uses:
      default-pool: backend
      rules: redirect
      profiles: [web, tls]
";

#[test]
fn a_document_describes_a_whole_https_application() {
    let (device, _) = fixture();
    let plan = workload(HTTPS_APPLICATION);
    let mut tx = device.workload(&plan, Some("https")).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    assert_eq!(preview.blockers, []);
    assert!(preview.is_ready());
    let native = |name: &str| {
        let found = preview
            .units
            .iter()
            .position(|u| u.footprint.contains(name));
        let at = found.unwrap_or_else(|| panic!("no unit for {name}"));
        (at, preview.units[at].native.clone())
    };
    let (last, listener) = native("ltm virtual /P/shop");
    for expected in [
        r#"{"context":"clientside","name":"/P/shop-tls"}"#,
        r#"{"name":"/P/shop-http"}"#,
        r#"{"context":"all","name":"/Common/websocket"}"#,
        r#""sourceAddressTranslation":{"type":"automap"}"#,
        r#""rules":["/P/shop-rule"]"#,
    ] {
        assert!(listener.contains(expected), "{expected}: {listener}");
    }
    assert_eq!(last, preview.units.len() - 1);
    assert!(
        native("ltm rule")
            .1
            .contains("HTTP::header insert X-Shop 1")
    );
}

/// The LTM policies of a virtual server are entries, from `uses` and from `spec`.
#[test]
fn a_document_attaches_ltm_policies() {
    let (device, fixture) = fixture();
    for name in ["/P/routing", "/P/headers"] {
        fixture.add_ltm_policy(name, &[]);
    }
    let text = HTTPS_APPLICATION
        .replace(
            "  listener:\n",
            "  routing: {kind: ltm/policy, role: edge, name: /P/routing, management: borrowed}\n  listener:\n",
        )
        .replace(
            "      snat: automap\n",
            "      snat: automap\n      policies: {/P/headers: null}\n",
        )
        .replace(
            "      rules: redirect\n",
            "      rules: redirect\n      policies: routing\n",
        );
    let mut tx = device.workload(&workload(&text), Some("https")).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    let listener = &preview.units.last().unwrap().native;
    assert!(
        listener.contains(r#""policies":[{"name":"/P/routing"},{"name":"/P/headers"}]"#),
        "{listener}"
    );
    assert_eq!(preview.blockers, []);
}

const ROUTING: &str = r"
version: 1
application: checkout
owner: payments
components:
  api: {kind: ltm/pool, role: edge, name: /P/api}
  web: {kind: ltm/pool, role: edge, name: /P/web}
  routing:
    kind: ltm/policy
    role: edge
    name: /P/a-routing
    spec:
      strategy: /Common/first-match
      rules:
        api:
          ordinal: 1
          conditions:
            - {http-host: {host: true, values: [api.example.net]}}
            - http-uri path starts-with values { /v1 /v2 }
          actions:
            - {forward: {select: true, pool: {ref: api}}}
            - {http-header: {insert: true, name: X-Shop, value: a b}}
        rest:
          ordinal: 2
          actions:
            - {forward: {select: true, pool: /P/web}}
";

/// The pools that the rules name go first, by reference and by their path.
#[test]
fn a_document_gives_the_rules_of_an_ltm_policy() {
    let (device, _) = fixture();
    let mut tx = device
        .workload(&workload(ROUTING), Some("routing"))
        .unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    for (unit, name) in preview
        .units
        .iter()
        .zip(["/P/api", "/P/web", "/P/a-routing"])
    {
        assert!(unit.footprint.contains(name), "{}", unit.footprint);
    }
    let native = &preview.units[2].native;
    for text in [
        r#""subPath":"Drafts""#,
        r#"{"host":true,"httpHost":true,"name":"0","values":["api.example.net"]}"#,
        r#""values":["/v1","/v2"]"#,
        r#""pool":"/P/api""#,
        r#""tmName":"X-Shop","value":"a b""#,
    ] {
        assert!(native.contains(text), "{text} in {native}");
    }
    let publish = r#"{"command":"publish","name":"/P/Drafts/a-routing"}"#;
    assert!(preview.units[3].native.contains(publish));
    assert_eq!(preview.blockers, []);
}

#[test]
fn a_rule_of_a_document_names_what_is_wrong() {
    for (before, after, expected) in [
        ("          ordinal: 2\n", "", "needs its ordinal"),
        ("{ref: api}", "{ref: missing}", "unknown component missing"),
        ("{ref: api}", "{ref: routing}", "wrong kind"),
        (
            "select: true, pool: /P/web",
            "chose: true",
            "has no word chose",
        ),
        ("select: true, pool: /P/web", "select: 1", "stands alone"),
        ("http-uri path", "http-uri path values", "needs braces"),
        (
            "        rest:",
            "        /P/rest:",
            "needs a name such as api",
        ),
    ] {
        let text = ROUTING.replace(before, after);
        assert_ne!(text, ROUTING);
        let document = Document::parse(&text).unwrap();
        let problem = compile(&document, "east-a", &placement()).unwrap_err();
        assert!(problem.message.contains(expected), "{expected}: {problem}");
    }
}

#[test]
fn an_https_application_is_made_changed_and_reverted() {
    let call = Call::new();
    let (device, fixture) = fixture();
    let run = |text: &str, id: &str| {
        let mut tx = device.workload(&workload(text), Some(id)).unwrap();
        tx.load(&call).unwrap();
        tx
    };
    let made = run(HTTPS_APPLICATION, "https").commit(&call).unwrap();
    assert!(made.is_committed());
    assert_eq!(
        fixture.virtual_profiles("/P/shop"),
        [
            "/P/shop-http",
            "/P/shop-tls",
            "/Common/websocket",
            "/Common/tcp"
        ]
    );
    let again = run(HTTPS_APPLICATION, "https-again");
    assert_eq!(again.preview().units, []);
    // The profile that the device added stays, and the preview names it.
    let preserved = &again.preview().preserved;
    assert_eq!(preserved.len(), 1, "{preserved:?}");
    assert_eq!(preserved[0].name.as_deref(), Some("/Common/tcp"));

    let text = HTTPS_APPLICATION
        .replace("snat: automap", "snat: none")
        .replace(
            "{context: all}",
            "{}, /Common/tcp: {context: serverside}, /Common/tcp-lan: {context: clientside}",
        );
    let mut changed = run(&text, "https-change");
    assert_eq!(changed.preview().units.len(), 1);
    let changed = changed.commit(&call).unwrap();
    assert!(changed.is_committed());
    let side = |profile: &str| {
        let key = ("/P/shop".to_owned(), profile.to_owned());
        fixture.state().contexts.get(&key).cloned()
    };
    assert_eq!(side("/Common/tcp").as_deref(), Some("serverside"));
    assert!(
        fixture
            .virtual_profiles("/P/shop")
            .contains(&"/Common/tcp-lan".to_owned())
    );
    assert!(changed.revert(&call).unwrap().is_committed());
    assert_eq!(side("/Common/tcp").as_deref(), Some("all"));
    assert_eq!(run(HTTPS_APPLICATION, "https-reverted").preview().units, []);

    // The delete also removes the profile that the device added.
    assert!(made.revert(&call).unwrap().is_committed());
    let state = fixture.state();
    assert!(
        state.virtuals.is_empty() && state.gtm.values().all(std::collections::BTreeMap::is_empty)
    );
}

#[test]
fn a_document_has_the_code_of_a_rule_in_one_place() {
    let error =
        |text: &str| compile(&Document::parse(text).unwrap(), "east-a", &placement()).unwrap_err();
    let digest = format!("sha256:{}", "0".repeat(64));
    let both = HTTPS_APPLICATION.replace(
        "    name: /P/shop-rule\n",
        &format!("    name: /P/shop-rule\n    document: {{format: irule, artifact: '{digest}'}}\n"),
    );
    assert!(error(&both).message.contains("both spec and document"));
    let empty = HTTPS_APPLICATION.replace(
        "      code: |\n        when HTTP_REQUEST {\n          HTTP::header insert X-Shop 1\n        }\n",
        "      code: ''\n",
    );
    assert!(error(&empty).message.contains("needs the text of an iRule"));
}

#[test]
fn a_program_adds_a_profile_as_an_entry_and_not_as_a_field() {
    let (device, fixture) = fixture();
    fixture.add_virtual("/P/listener", &["/Common/http", "/P/ASM_shop"]);
    let key = ObjectRef::new("ltm/virtual", "/P/listener");
    let mut change = device.transaction(None);
    change.set(&key, &["profiles"], "/Common/http".into());
    change.load(&Call::new()).unwrap();
    assert!(!change.preview().is_ready());
    assert_eq!(change.preview().units_for_execution().len(), 0);

    for (snat, refused) in [("automap", false), ("/P/addresses", false), ("yes", true)] {
        let mut change = device.transaction(None);
        change.set(&key, &["snat"], snat.into());
        change.load(&Call::new()).unwrap();
        assert_eq!(!change.preview().is_ready(), refused, "{snat}");
    }
}

#[test]
fn a_translation_in_its_native_form_is_refused_before_the_device_sees_it() {
    let (device, _) = fixture();
    let key = ObjectRef::new("ltm/virtual", "/P/new");
    for (field, ready) in [("snat", true), ("source-address-translation", false)] {
        let mut change = device.transaction(None);
        let fields: [(String, Value); 2] = [
            ("destination".into(), "/P/192.0.2.9:80".into()),
            (field.into(), "automap".into()),
        ];
        change.add(&key, fields);
        change.load(&Call::new()).unwrap();
        let blockers = &change.preview().blockers;
        assert_eq!(blockers.is_empty(), ready, "{blockers:?}");
        if !ready {
            let says = |text: &str| blockers.iter().any(|b| b.message.contains(text));
            assert!(says("set snat to none"), "{blockers:?}");
            assert!(
                says("source-address-translation has nested fields"),
                "{blockers:?}"
            );
        }
    }
}

#[test]
fn the_same_address_as_text_is_no_change() {
    let call = Call::new();
    let (device, fixture) = fixture();
    fixture.add_listener("/P/listener", "192.0.2.10:443");
    let node = ObjectRef::new("ltm/node", "/P/web1");
    let mut tx = device.transaction(None);
    tx.add(&node, [("address".into(), "192.0.2.11".into())]);
    tx.load(&call).unwrap();
    assert!(tx.commit(&call).unwrap().is_committed());

    let mut tx = device.transaction(None);
    let listener = ObjectRef::new("ltm/virtual", "/P/listener");
    tx.set(&listener, &["destination"], "/P/192.0.2.10:443".into());
    tx.set(&node, &["address"], "192.0.2.11".into());
    tx.load(&call).unwrap();
    assert_eq!(tx.preview().blockers, []);
    assert_eq!(tx.preview().units, []);
    let mut tx = device.transaction(None);
    tx.set(&node, &["address"], "192.0.2.12".into());
    tx.load(&call).unwrap();
    assert!(!tx.preview().is_ready());
}

#[test]
fn a_change_that_no_revert_can_undo_says_so_before_the_commit() {
    let call = Call::new();
    let (device, fixture) = fixture();
    let node = ObjectRef::new("ltm/node", "/P/web1");
    let monitor = ObjectRef::new("ltm/monitor/tcp", "/P/tcp");
    let answers = ObjectRef::new("gtm/pool/a", "/P/answers");
    let mut tx = device.transaction(None);
    tx.add(&node, [("address".into(), "192.0.2.11".into())]);
    tx.add(&monitor, []);
    tx.load(&call).unwrap();
    assert!(tx.commit(&call).unwrap().is_committed());
    fixture.add_object("gtm/pool/a", "/P/answers", &serde_json::json!({}));

    // A description that was empty is empty again after the revert.
    let mut tx = device.transaction(None);
    tx.set(&node, &["description"], "one".into());
    tx.load(&call).unwrap();
    assert_eq!(tx.preview().irreversible, []);
    assert_eq!(tx.preview().warnings, []);
    let changed = tx.commit(&call).unwrap();
    assert!(changed.revert(&call).unwrap().is_committed());

    // The catalogue has no default for the interval, which this read lacks.
    let mut tx = device.transaction(None);
    tx.set(&monitor, &["interval"], 7.into());
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert_eq!(preview.irreversible.len(), 1);
    assert!(
        preview.irreversible[0]
            .message
            .contains("interval cannot be undone")
    );

    // No record shows that this device clears a field of a DNS pool.
    let mut tx = device.transaction(None);
    tx.set(&answers, &["description"], "one".into());
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert_eq!(preview.irreversible, []);
    assert_eq!(preview.warnings.len(), 1);
    assert!(
        preview.warnings[0]
            .message
            .contains("the revert would be refused")
    );
}

#[test]
fn the_translation_leaves_a_pool_and_comes_back_to_it() {
    let call = Call::new();
    let (device, fixture) = fixture();
    fixture.add_virtual("/P/listener", &["/Common/tcp"]);
    let key = ObjectRef::new("ltm/virtual", "/P/listener");
    let set = |snat: &str| {
        let mut tx = device.transaction(None);
        tx.set(&key, &["snat"], snat.into());
        tx.load(&call).unwrap();
        tx.commit(&call).unwrap()
    };
    let native =
        || fixture.state().virtual_fields["/P/listener"]["sourceAddressTranslation"].clone();
    let to_pool = set("/P/addresses");
    assert_eq!(native()["pool"], "/P/addresses");
    to_pool.revert(&call).unwrap();
    assert_eq!(native(), serde_json::json!({"type": "none"}));
    set("/P/addresses");
    let away = set("automap");
    assert_eq!(native(), serde_json::json!({"type": "automap"}));
    away.revert(&call).unwrap();
    assert_eq!(native()["pool"], "/P/addresses");
}

#[test]
fn a_workload_with_a_new_rule_over_tmsh_is_refused_before_it_sends_anything() {
    let fixture = Fixture::with_pool("/P/shared", &[]);
    let driver = TmshDriver::new(Connection::tmsh(fixture.clone()));
    let adaptor = Adaptor::open([("east-a", driver)], Providers::in_memory()).unwrap();
    let device = adaptor.device("east-a").unwrap();
    let text = r"
version: 1
application: shop
owner: web-team
components:
  redirect:
    kind: ltm/rule
    role: edge
    name: /P/shop-rule
    spec: {code: 'when HTTP_REQUEST { set a 1 }'}
";
    let call = Call::new();
    let mut tx = device.workload(&workload(text), Some("shop")).unwrap();
    tx.load(&call).unwrap();
    let preview = tx.preview();
    let claim = preview
        .blockers
        .iter()
        .find(|b| b.message.contains("no fence for a claim"));
    assert!(
        claim.is_some_and(|b| b.message.contains("use REST")),
        "{:?}",
        preview.blockers
    );
    assert!(tx.commit(&call).is_err());
    assert_eq!(fixture.state().commits, 0);
}

/// The catalogue does not describe each option of a member that a device gives.
#[test]
fn a_removed_member_comes_back_with_the_options_that_the_catalogue_lacks() {
    let call = Call::new();
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shared", &[("/P/a:80", 1), ("/P/b:80", 2)]);
        let members = || fixture.state().pools["/P/shared"].members.clone();
        {
            let mut state = fixture.state();
            let pool = state.pools.get_mut("/P/shared").unwrap();
            for member in pool.members.values_mut() {
                member.other.insert("delayTimeout".into(), 5.into());
            }
        }
        let adaptor = if driver == "rest" {
            let rest = RestDriver::new(Connection::exchange(fixture.clone()));
            Adaptor::open([("east-a", rest)], Providers::in_memory())
        } else {
            let tmsh = TmshDriver::new(Connection::tmsh(fixture.clone()));
            Adaptor::open([("east-a", tmsh)], Providers::in_memory())
        };
        let device = adaptor.unwrap().device("east-a").unwrap();
        let pool = ObjectRef::new("ltm/pool", "/P/shared");
        let mut tx = device.transaction(None);
        tx.delete(&pool.part("ltm/pool/members", "/P/b:80"));
        let removed = tx.commit(&call).unwrap();
        assert!(removed.is_committed());
        assert_eq!(members().len(), 1, "{driver}");
        assert!(removed.revert(&call).unwrap().is_committed(), "{driver}");
        assert_eq!(members()["/P/b:80"].ratio, 2, "{driver}");
        let delay = &members()["/P/b:80"].other["delayTimeout"];
        assert_eq!(delay.to_string().trim_matches('"'), "5", "{driver}");
    }

    let west = dns_fixture();
    let members = || west.state().gtm["gtm/pool/a"]["/P/answers"]["membersReference"].clone();
    {
        let mut state = west.state();
        let pools = state.gtm.get_mut("gtm/pool/a").unwrap();
        let reference = &mut pools.get_mut("/P/answers").unwrap()["membersReference"];
        for item in reference["items"].as_array_mut().unwrap() {
            item["limitMaxBps"] = 7.into();
        }
    }
    let device = dns_device(&west, Providers::in_memory());
    let pool = bigip_control::ObjectRef::new("gtm/pool/a", "/P/answers");
    let mut tx = device.transaction(None);
    tx.delete(&pool.part("gtm/pool/a/members", "/P/edge-green:/P/listener-green"));
    let removed = tx.commit(&call).unwrap();
    assert_eq!(members()["items"].as_array().unwrap().len(), 1);
    assert!(removed.revert(&call).unwrap().is_committed());
    let limit = &members()["items"][1]["limitMaxBps"];
    assert_eq!(limit.to_string().trim_matches('"'), "7");
}

#[test]
fn one_commit_that_adds_and_removes_a_dns_member_is_reverted() {
    let call = Call::new();
    let west = dns_fixture();
    let pool = bigip_control::ObjectRef::new("gtm/pool/a", "/P/answers");
    let member = |name: &str| pool.clone().part("gtm/pool/a/members", name);
    let items = |west: &Fixture, kind: &str, name: &str, list: &str| {
        west.state().gtm[kind][name][list]["items"].clone()
    };
    {
        let mut state = west.state();
        let server = state.gtm.get_mut("gtm/server").unwrap();
        let entries = &mut server.get_mut("/P/edge-blue").unwrap()["virtualServersReference"];
        let spare = serde_json::json!({"name": "spare", "fullPath": "spare"});
        entries["items"].as_array_mut().unwrap().push(spare);
    }
    let members = || items(&west, "gtm/pool/a", "/P/answers", "membersReference");
    let before = members();
    let device = dns_device(&west, Providers::in_memory());
    let commit = |request: &str, gone: &str| {
        let mut tx = device.transaction(Some(request));
        tx.add(&member("/P/edge-blue:spare"), []);
        tx.delete(&member(gone));
        let made = tx.commit(&call).unwrap();
        assert!(made.is_committed());
        // The run sent the place 2, and the device closed the gap.
        assert_eq!(members()[1]["name"], "/P/edge-blue:spare");
        assert_eq!(members()[1]["memberOrder"], 1);
        made
    };
    let named = |all: &serde_json::Value| -> Vec<_> {
        let all = all.as_array().unwrap().iter();
        all.map(|one| (one["name"].clone(), one["memberOrder"].clone()))
            .collect()
    };
    // The place of the first member goes to the second one, and the last place is free.
    for member in before.as_array().unwrap() {
        let gone = member["name"].as_str().unwrap();
        let made = commit(gone, gone);
        assert!(made.revert(&call).unwrap().is_committed(), "{gone}");
        assert_eq!(named(&members()), named(&before), "{gone}");
    }

    // Another writer moves the new member after the commit.
    let made = commit("swap-again", "/P/edge-green:/P/listener-green");
    {
        let mut state = west.state();
        state.generation += 1;
        let generation = state.generation;
        let answers = state.gtm.get_mut("gtm/pool/a").unwrap();
        let answers = answers.get_mut("/P/answers").unwrap();
        answers["generation"] = generation.into();
        answers["membersReference"]["items"][1]["memberOrder"] = 5.into();
    }
    let refused = made.revert(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.preview.changed");
}

/// The records of a data group, the DNS entry of a managed bridge and a WAF policy of a
/// virtual server: each from the document to the revert, over each driver.
#[test]
fn a_document_of_entries_is_made_one_time_and_reverted_over_each_driver() {
    let call = Call::new();
    let waf = WAF_BRIDGE
        .replace(
            "entry: waf}",
            "entry: shop, management: managed, spec: {ordinal: 1}}",
        )
        .replace(
            "{description: protected}",
            "{destination: '192.0.2.10:443'}",
        );
    let records = [
        ("blocked.example.net", "operator"),
        ("www.example.net", "v0"),
    ];
    let records = records.map(|(name, data)| (name.to_owned(), data.to_owned()));
    for tmsh in [false, true] {
        for (case, plan) in [
            ("records", workload(TABLE)),
            ("dns", managed_bridge()),
            ("waf", workload(&waf)),
        ] {
            let fixture = dns_fixture();
            fixture.add_waf_policy_at("w1", "/P/protection", &serde_json::json!({}));
            fixture.add_ltm_policy("/P/routing", &[("rest", "5", "/P/protection")]);
            fixture.add_listener("/P/listener", "192.0.2.10:443");
            fixture.add_virtual("/P/listener", &["/Common/tcp", "/Common/http"]);
            let group = ("/P/hosts".to_owned(), (records.clone().into(), 100));
            fixture.state().data_groups.extend([group]);
            let driver: bigip_control::blocking::Driver = if tmsh {
                TmshDriver::new(Connection::tmsh(fixture.clone())).into()
            } else {
                RestDriver::new(Connection::exchange(fixture.clone())).into()
            };
            let authority = plan.authority().to_owned();
            let adaptor =
                Adaptor::open([(authority.as_str(), driver)], Providers::in_memory()).unwrap();
            let device = adaptor.device(&authority).unwrap();
            let seen = || {
                let state = fixture.state();
                let rules = &state.ltm_policies["/P/routing"]["rulesReference"]["items"];
                let mut rules: Vec<_> = rules.as_array().unwrap().iter().collect();
                rules.sort_by_key(|rule| rule["name"].to_string());
                let rules: Vec<_> = rules.iter().map(|rule| rule["name"].clone()).collect();
                let group = state.data_groups["/P/hosts"].0.clone();
                (group, rules, state.virtuals["/P/listener"].clone())
            };
            let before = (seen(), dns_names(&fixture));
            let commit = |id: &str| {
                let mut tx = device.workload(&plan, Some(id)).unwrap();
                tx.commit(&call)
                    .unwrap_or_else(|error| panic!("{case} tmsh {tmsh}: {error}"))
            };
            let made = commit("made");
            assert!(made.is_committed(), "{case} tmsh {tmsh}");
            assert_ne!((seen(), dns_names(&fixture)), before, "{case} tmsh {tmsh}");
            assert_eq!(seen().0["blocked.example.net"], "operator");
            assert!(!commit("again").is_committed(), "{case} tmsh {tmsh}");
            assert!(made.revert(&call).unwrap().is_committed());
            assert_eq!((seen(), dns_names(&fixture)), before, "{case} tmsh {tmsh}");
        }
    }
}

#[test]
fn a_native_workload_can_prepare_a_policy_draft_without_a_publish_step() {
    let (device, _) = fixture();
    let document = ROUTING.replace(
        "    name: /P/a-routing\n",
        "    name: /P/a-routing\n    activation: draft\n",
    );
    let mut transaction = device
        .workload(&workload(&document), Some("routing-draft"))
        .unwrap();
    transaction.load(&Call::new()).unwrap();
    let preview = transaction.preview();
    assert!(preview.blockers.is_empty(), "{:?}", preview.blockers);
    let policy = preview.units.last().unwrap();
    assert!(policy.native.contains(r#""subPath":"Drafts""#));
    assert!(!policy.native.contains(r#""command":"publish""#));
}

#[test]
fn a_policy_publication_requires_its_original_native_draft_attempt() {
    let (device, _) = fixture();
    let mut transaction = device.transaction(Some("publish-without-draft-proof"));
    let policy = ObjectRef::new("ltm/policy", "/P/routing");
    transaction.activation(&policy, bigip_control::Activation::PublishDraft);
    let failure = transaction.qualify(&Call::new()).unwrap_err();
    assert_eq!(failure.problem().code, "bigip.preview.incomplete-baseline");
    assert_eq!(failure.problem().delivery, bigip_control::Delivery::NotSent);
}

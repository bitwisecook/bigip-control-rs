// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::application::native::{Document, Placement, Workload, compile, compile_estate};
use bigip_control::blocking::{Adaptor, Device, Estate, Providers, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Adoption, Call, Change, Class, Edit, pool};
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

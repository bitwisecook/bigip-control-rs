// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An extension of a customer: a `vip-pool` kind, a placement rule, an
//! allocator and the names of the organisation.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;

use bigip_control::allocation::{Binding, Family, FixtureAllocator, Object, Proposal, Query};
use bigip_control::application::native::{
    Document, NameFacts, NameMatch, NameRequest, NameSource, Names, NamingPolicy,
    PlacementAuthorities, ProposedName, compile_for_placement, names_for_placement,
};
use bigip_control::blocking::{Adaptor, Adoption, Estate as Stages, Providers, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::estate::{Custom, Demand, Estate, Functions, Part, Placement, Unit};
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, ObjectRef, Problem};
use bigip_transport_fixture::Device;

const VIP_POOL: &str = "acme/vip-pool";
const OLD: &str = "198.51.100.1:443";

const ESTATE: &str = "\
estate edge
device edge-1 -labels {site east}
device edge-2 -labels {site west}
role edge -folder /P -choose has-pool
rule one-pool -placement one-pool
custom acme/vip-pool web -version 1 -labels {purpose public-web scope internet} -on edge-2
";

const DOCUMENT: &str = "
version: 1
application: checkout
owner: payments
components:
  web:
    kind: ltm/virtual
    role: edge
    spec:
      destination: {deferred: web.destination}
  backend:
    kind: ltm/pool
    role: edge
    spec:
      load-balancing-mode: ratio-member
";

fn functions() -> Functions {
    fn pools(unit: &Unit) -> impl Iterator<Item = &Custom> {
        unit.customs.iter().filter(|item| item.kind == VIP_POOL)
    }
    Functions::new()
        .with("has-pool", |_: &[String], part: Part| {
            let units = part
                .units
                .into_iter()
                .filter(|unit| pools(unit).count() > 0);
            units.map(|unit| unit.name).collect::<Vec<_>>()
        })
        .with("one-pool", |_: &[String], placement: Placement| {
            let units = placement.units("edge").iter();
            units
                .filter(|unit| pools(unit).count() != 1)
                .map(|unit| format!("{} needs one address range", unit.name))
                .collect::<Vec<_>>()
        })
}

/// `VS_<application>_<address>` in the folder of the placement.
struct Acme(u32);

impl NamingPolicy for Acme {
    fn version(&self) -> String {
        format!("acme-{}", self.0)
    }

    fn render(&self, request: &NameRequest) -> Result<Option<ProposedName>, Problem> {
        let (prefix, rule) = match request.kind.as_str() {
            "ltm/virtual" => ("VS", "virtual"),
            "ltm/pool" => ("PL", "pool"),
            _ => return Ok(None),
        };
        let address = request.facts.get("address").ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "acme.name.address",
                "the name needs its address",
            )
        })?;
        let folder = request.folder.as_deref().unwrap_or("/Common");
        Ok(Some(ProposedName {
            path: format!(
                "{folder}/{prefix}_{}_{}",
                request.application.to_uppercase(),
                address.replace('.', "_")
            ),
            rule: rule.into(),
            explanation: format!("{prefix}, the application and {address}"),
        }))
    }

    fn recognise(&self, object: &ObjectRef) -> Result<Vec<NameMatch>, Problem> {
        let name = object.name.as_deref().unwrap_or_default();
        let labels = |app: &str| [("application".to_owned(), app.to_lowercase())].into();
        let mut found = vec![];
        if let Some((app, _)) = name
            .rsplit_once('/')
            .and_then(|(_, leaf)| leaf.strip_prefix("VS_")?.split_once('_'))
        {
            for rule in ["virtual", "east-legacy"] {
                found.push(NameMatch {
                    rule: rule.into(),
                    labels: labels(app),
                });
            }
        }
        Ok(found)
    }
}

fn placed() -> Placement {
    let estate = Estate::from_text(ESTATE, &functions()).unwrap();
    let snapshot = estate.snapshot([]).unwrap();
    snapshot.place(&Demand::new("checkout", ["edge"])).unwrap()
}

fn authorities() -> PlacementAuthorities {
    [("edge".into(), [("edge-2".into(), "edge-2".into())].into())].into()
}

fn facts(address: &str) -> NameFacts {
    let facts = BTreeMap::from([("address".to_owned(), address.to_owned())]);
    ["web", "backend"]
        .map(|component| (component.to_owned(), facts.clone()))
        .into()
}

fn names(text: &str, policy: u32, address: &str, bound: &Names) -> Result<Names, Problem> {
    names_for_placement(
        &Document::parse(text).unwrap(),
        &placed(),
        &authorities(),
        &Acme(policy),
        &facts(address),
        bound,
    )
}

fn path<'a>(names: &'a Names, id: &str) -> &'a str {
    &names.get(id, "edge-2").unwrap().path
}

fn virtual_server(name: &str) -> ObjectRef {
    ObjectRef::new("ltm/virtual", name)
}

#[test]
fn a_service_goes_from_the_kind_of_the_customer_to_a_named_device_change() {
    let call = Call::new();
    let device = Device::default();
    device.add_listener("/P/web", OLD);
    let pool = [10, 11].map(|last| IpAddr::from([192, 0, 2, last]));
    let ipam =
        Arc::new(FixtureAllocator::new("ipam", "1").pool("internet", "edge", "public-web", pool));
    let folder = std::env::temp_dir().join(format!("bigip-extension-{}", std::process::id()));
    let adaptor = Adaptor::open(
        [(
            "edge-2",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::journal(&folder).unwrap().allocator(ipam.clone()),
    )
    .unwrap();

    // The brownfield virtual server keeps its name, and gets an owner.
    let web = virtual_server("/P/web");
    let adoption = Adoption {
        owner: "payments".into(),
        managed: vec![],
        actor: "engineer".into(),
        approval: "fixture".into(),
    };
    let edge = adaptor.device("edge-2").unwrap();
    edge.adopt(&call, std::slice::from_ref(&web), &adoption, None)
        .unwrap();
    let bound = Names::default().adopt("web", "edge-2", &web);

    // The kind of the customer says what to ask the allocator.
    let placement = placed();
    let unit = &placement.units("edge")[0];
    assert_eq!(unit.name, "edge-2");
    let label = |name| unit.customs[0].label(name).unwrap().to_owned();
    let query = Query {
        scope: label("scope"),
        purpose: label("purpose"),
        family: Family::V4,
        labels: [].into(),
        limit: 1,
    };
    let allocations = adaptor.allocations("ipam").unwrap();
    let found = allocations.candidates(&call, &query).unwrap();
    let proposal = Proposal {
        id: "checkout/web/v4".into(),
        scope: query.scope,
        pool: found.candidates[0].pool.clone(),
        purpose: query.purpose,
        family: Family::V4,
        address: None,
        units: 1,
        until: Some(bigip_control::clock::since_epoch().as_secs() + 600),
    };
    let record = allocations
        .reserve(&call, "release-1", &proposal, &found.revision)
        .unwrap();
    let address = record.address().unwrap().to_string();

    let names = names(DOCUMENT, 3, &address, &bound).unwrap();
    assert_eq!(path(&names, "web"), "/P/web");
    let backend = "/P/PL_CHECKOUT_192_0_2_10";
    assert_eq!(path(&names, "backend"), backend);
    let document = Document::parse(DOCUMENT)
        .unwrap()
        .supply(
            &[(
                "web.destination".to_owned(),
                format!("{address}:443").into(),
            )]
            .into(),
        )
        .unwrap()
        .with_names(names);
    let workloads = compile_for_placement(&document, &placement, &authorities()).unwrap();

    let stages = Stages::new(adaptor, vec![]);
    let stage = Stage {
        name: "edge".into(),
        devices: vec!["edge-2".into()],
    };
    let mut tx = stages.transaction("release-1", &stage);
    tx.use_workload(&workloads).unwrap();
    let object = Object {
        authority: "edge-2".into(),
        kind: "ltm/virtual".into(),
        name: "/P/web".into(),
    };
    let binding = Binding {
        objects: [object].into(),
        keep_until: None,
    };
    tx.use_allocation(&record.id, binding).unwrap();
    let preview = tx.preview(&call).unwrap();
    assert!(preview[0].1.is_ready(), "{:?}", preview[0].1.blockers);
    assert_eq!(device.state().commits, 0);
    assert_eq!(ipam.requests().len(), 1);

    tx.commit(&call).unwrap();
    let after = device.state();
    assert_eq!(after.listeners["/P/web"].destination, "192.0.2.10:443");
    assert!(after.pools.contains_key(backend));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_bound_name_stays_when_the_policy_or_its_facts_change() {
    let first = names(DOCUMENT, 3, "192.0.2.10", &Names::default()).unwrap();
    let NameSource::Policy {
        version,
        rule,
        explanation,
    } = &first.get("web", "edge-2").unwrap().source
    else {
        panic!("the policy gives the name")
    };
    assert_eq!((version.as_str(), rule.as_str()), ("acme-3", "virtual"));
    assert!(explanation.contains("192.0.2.10"));

    let saved = serde_json::to_string(&first).unwrap();
    let read: Names = serde_json::from_str(&saved).unwrap();
    let second = names(DOCUMENT, 4, "192.0.2.11", &read).unwrap();
    assert_eq!(second, first);
}

#[test]
fn a_different_explicit_name_is_a_conflict_and_the_same_name_is_not() {
    let bound = Names::default().adopt("web", "edge-2", &virtual_server("/P/web"));
    let explicit = |name: &str| {
        let text = DOCUMENT.replace(
            "kind: ltm/virtual",
            &format!("kind: ltm/virtual\n    name: {name}"),
        );
        names(&text, 3, "192.0.2.10", &bound)
    };
    assert_eq!(explicit("/P/web").unwrap().iter().count(), 2);
    let problem = explicit("/P/new").unwrap_err();
    assert_eq!(
        (problem.class, problem.code.as_str()),
        (Class::Conflict, "bigip.naming.conflict")
    );
    // The name of an object of another kind is not a name of this component.
    let pool = Names::default().adopt("web", "edge-2", &ObjectRef::new("ltm/pool", "/P/web"));
    let problem = names(DOCUMENT, 3, "192.0.2.10", &pool).unwrap_err();
    assert_eq!(problem.code, "bigip.naming.conflict");
}

#[test]
fn a_name_that_is_not_safe_is_refused() {
    let code =
        |text: &str, address: &str| names(text, 3, address, &Names::default()).unwrap_err().code;
    assert_eq!(code(DOCUMENT, "10 20"), "bigip.naming.invalid");
    let monitor = DOCUMENT.replace("ltm/pool", "ltm/monitor/tcp");
    assert_eq!(code(&monitor, "192.0.2.10"), "bigip.naming.missing");
    let fixed = |text: &str, path| {
        let document = Document::parse(text).unwrap();
        let (facts, bound) = (NameFacts::new(), Names::default());
        names_for_placement(
            &document,
            &placed(),
            &authorities(),
            &Fixed(path),
            &facts,
            &bound,
        )
        .unwrap_err()
    };
    let twins = format!("{DOCUMENT}  second:\n    kind: ltm/pool\n    role: edge\n");
    assert_eq!(fixed(&twins, "/P/one").code, "bigip.naming.conflict");
    assert_eq!(fixed(DOCUMENT, "/P/../one").code, "bigip.naming.invalid");
    let outside = fixed(DOCUMENT, "/Payroll/one");
    assert_eq!(outside.code, "bigip.naming.invalid");
    assert!(outside.message.contains("the folder /P"), "{outside}");

    // The problem of the policy arrives as it is.
    let problem = names_for_placement(
        &Document::parse(DOCUMENT).unwrap(),
        &placed(),
        &authorities(),
        &Acme(3),
        &NameFacts::new(),
        &Names::default(),
    )
    .unwrap_err();
    assert_eq!(problem.code, "acme.name.address");

    // Without names, the document is refused as before.
    let document = Document::parse(DOCUMENT).unwrap();
    assert!(compile_for_placement(&document, &placed(), &authorities()).is_err());
}

struct Fixed(&'static str);

impl NamingPolicy for Fixed {
    fn version(&self) -> String {
        "fixed".into()
    }

    fn render(&self, _: &NameRequest) -> Result<Option<ProposedName>, Problem> {
        Ok(Some(ProposedName {
            path: self.0.into(),
            ..ProposedName::default()
        }))
    }
}

#[test]
fn a_recognised_name_is_evidence_and_can_be_ambiguous() {
    let found = Acme(3)
        .recognise(&virtual_server("/Common/VS_SHOP_1"))
        .unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].labels["application"], "shop");
    let none = Fixed("/P/one").recognise(&virtual_server("/P/web"));
    assert_eq!(none.unwrap(), []);
}

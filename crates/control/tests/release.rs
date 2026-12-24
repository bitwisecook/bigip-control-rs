// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One service through three estates: two independent peers, a folder that is
//! delegated, and a DNS that cannot tell the two revisions apart. The release
//! strategy, the traffic control and the dispatch can each change alone.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bigip_control::application::native::{Document, PlacementAuthorities, compile_for_placement};
use bigip_control::application::{
    Error as ReleaseError, ReleaseStrategy, ReleaseView, Scope, StageIntent, Strategy,
    TrafficControl, TrafficScopes, TrafficStage,
};
use bigip_control::blocking::{Adaptor, Estate, EstateState, Providers, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::estate::{Demand, Estate as Definition, Functions};
use bigip_control::transport::Connection;
use bigip_control::{
    Adoption, Call, Class, Edit, Error, FieldPath, ObjectRef, Observation, Problem, Value, pool,
};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/release";
const BLUE: &str = "/P/blue:8443";
const GREEN: &str = "/P/green:8443";
const FULL: u16 = 10_000;
/// The sessions of a member that takes traffic. A device gives the second one
/// when the pool has a monitor.
const IN_USE: [&str; 2] = ["user-enabled", "monitor-enabled"];

/// Moves traffic with the ratios of two pool members. A member with no share
/// is disabled, because a ratio cannot be zero.
struct Ratios {
    pool: &'static str,
}

impl TrafficControl for Ratios {
    fn version(&self) -> String {
        "acme/ratios-1".into()
    }

    fn resources(&self, _: &str, _: &str) -> Result<Vec<ObjectRef>, Problem> {
        Ok(vec![pool(self.pool)])
    }

    fn edits(&self, _: &str, _: &str, green: u16) -> Result<Vec<Edit>, Problem> {
        let set = |member: &str, field: &str, value: Value| Edit::Set {
            key: pool(self.pool),
            path: FieldPath::new(["members", member, field]),
            value,
        };
        let member = |name: &str, share: u16| {
            let session = if share == 0 {
                "user-disabled"
            } else {
                "user-enabled"
            };
            let mut edits = vec![set(name, "session", Value::Text(session.into()))];
            if share > 0 {
                edits.push(set(name, "ratio", Value::Integer(i64::from(share / 100))));
            }
            edits
        };
        Ok([member(BLUE, FULL - green), member(GREEN, green)].concat())
    }

    fn share(&self, _: &str, _: &str, resources: &[&Observation]) -> Option<u16> {
        let pool = resources.first()?;
        let weight = |name: &str| {
            let member = pool.parts.get(name)?;
            let (session, ratio) = (member.field("session"), member.field("ratio"));
            match (session.value()?, ratio.value()?) {
                (Value::Text(session), Value::Integer(ratio)) => {
                    Some(if IN_USE.contains(&&**session) {
                        *ratio
                    } else {
                        0
                    })
                }
                _ => None,
            }
        };
        let (blue, green) = (weight(BLUE)?, weight(GREEN)?);
        u16::try_from(green * i64::from(FULL) / (blue + green).max(1)).ok()
    }
}

/// The strategy of the customer: a small canary where traffic can move, one
/// step back to compare, then all.
struct CanaryAndBack;

impl ReleaseStrategy for CanaryAndBack {
    fn stages(&self, view: &ReleaseView) -> Result<Vec<StageIntent>, ReleaseError> {
        let open: Vec<_> = view
            .scopes
            .iter()
            .filter(|(_, scope)| scope.excluded.is_none())
            .map(|(name, _)| name.clone())
            .collect();
        let stage = |name: &str, share: u16| StageIntent {
            name: name.into(),
            green: open.iter().map(|scope| (scope.clone(), share)).collect(),
        };
        Ok(vec![
            stage("canary", 1_000),
            stage("back", 0),
            stage("all", FULL),
        ])
    }
}

/// The stages that an external planner gives as data.
const EXTERNAL: &str = r#"[
    {"name": "tenth", "green": {"edge": 1000}},
    {"name": "half", "green": {"edge": 5000}},
    {"name": "all", "green": {"edge": 10000}}
]"#;

fn canary() -> Strategy {
    let stage = |share| [("edge".to_owned(), share)].into();
    Strategy::Canary {
        stages: vec![stage(1_000), stage(FULL)],
    }
}

/// The service, which is the same in each estate.
fn service(scopes: &[(&str, Option<&str>)]) -> ReleaseView {
    ReleaseView {
        application: "checkout".into(),
        blue_revision: "v1".into(),
        green_revision: "v2".into(),
        scopes: scopes
            .iter()
            .map(|(name, excluded)| {
                let scope = Scope {
                    granularity: 100,
                    excluded: excluded.map(str::to_owned),
                    ..Scope::default()
                };
                ((*name).to_owned(), scope)
            })
            .collect(),
    }
}

/// A device on which blue has all the traffic.
fn device(pool: &str) -> Device {
    let device = Device::with_pool(pool, &[(BLUE, 100), (GREEN, 1)]);
    let mut state = device.state();
    let members = &mut state.pools.get_mut(pool).unwrap().members;
    members.get_mut(GREEN).unwrap().session = "user-disabled".into();
    drop(state);
    device
}

/// The weights of blue and green. A disabled member has none.
fn weights(device: &Device, pool: &str) -> [i64; 2] {
    let state = device.state();
    [BLUE, GREEN].map(|name| {
        let member = &state.pools[pool].members[name];
        if member.session == "user-enabled" {
            member.ratio
        } else {
            0
        }
    })
}

struct Journal(PathBuf);

impl Journal {
    fn new(name: &str) -> Self {
        let name = format!("bigip-release-{name}-{}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn estate(devices: &[(&str, &Device)], journal: &Path) -> Estate {
    let drivers = devices.iter().map(|(name, device)| {
        let exchange = Connection::exchange((*device).clone());
        (*name, RestDriver::new(exchange))
    });
    let adaptor = Adaptor::open(drivers, Providers::journal(journal).unwrap()).unwrap();
    Estate::new(adaptor, vec![])
}

fn on(devices: &[&str]) -> TrafficScopes {
    let devices = devices.iter().map(|name| (*name).to_owned()).collect();
    [("edge".to_owned(), devices)].into()
}

fn draft(
    estate: &Estate,
    stage: &TrafficStage,
    scopes: &TrafficScopes,
    control: Ratios,
) -> bigip_control::blocking::EstateTransaction {
    let devices = scopes["edge"].iter().cloned().collect();
    let place = Stage {
        name: stage.name.clone(),
        devices,
    };
    let mut tx = estate.transaction("checkout-v2", &place);
    tx.use_traffic_stage(stage, scopes, Arc::new(control))
        .unwrap();
    tx
}

fn code(error: &Error) -> String {
    error.problem().code.clone()
}

/// Runs a release on two peers, and returns the weights after each stage.
fn release(name: &str, strategy: &(impl ReleaseStrategy + ?Sized), parallel: usize) -> Vec<i64> {
    let journal = Journal::new(name);
    let peers = [device(POOL), device(POOL)];
    let estate = estate(&[("a", &peers[0]), ("b", &peers[1])], &journal.0).parallel(parallel);
    let scopes = on(&["a", "b"]);
    let mut seen = vec![];
    for stage in service(&[("edge", None)]).stages(strategy).unwrap() {
        draft(&estate, &stage, &scopes, Ratios { pool: POOL })
            .commit(&Call::new())
            .unwrap();
        let [a, b] = peers.each_ref().map(|peer| weights(peer, POOL));
        assert_eq!(a, b, "the peers have one share");
        seen.push(a[1]);
    }
    seen
}

#[test]
fn each_strategy_and_dispatch_moves_the_same_service() {
    let external: Vec<StageIntent> = serde_json::from_str(EXTERNAL).unwrap();
    for parallel in [1, 10] {
        let name = |strategy| format!("{strategy}-{parallel}");
        assert_eq!(release(&name("built-in"), &canary(), parallel), [10, 100]);
        assert_eq!(
            release(&name("own"), &CanaryAndBack, parallel),
            [10, 0, 100]
        );
        let seen = release(&name("external"), external.as_slice(), parallel);
        assert_eq!(seen, [10, 50, 100]);
    }
}

#[test]
fn a_pool_with_a_monitor_moves_the_same_service() {
    let journal = Journal::new("monitored");
    let edge = device(POOL);
    edge.state().pools.get_mut(POOL).unwrap().monitored = true;
    let estate = estate(&[("a", &edge)], &journal.0);
    let call = Call::new();
    let key = pool(POOL);
    let view = estate
        .adaptor()
        .device("a")
        .unwrap()
        .load(&call, std::slice::from_ref(&key))
        .unwrap();
    let blue = &view.observation(&key).unwrap().parts[BLUE];
    let shown = Value::Text("monitor-enabled".into());
    assert_eq!(blue.field("session").value(), Some(&shown));
    // The second stage starts only if the control reads the 10 percent of the first one.
    let mut seen = vec![];
    for stage in service(&[("edge", None)]).stages(&canary()).unwrap() {
        draft(&estate, &stage, &on(&["a"]), Ratios { pool: POOL })
            .commit(&call)
            .unwrap();
        seen.push(weights(&edge, POOL)[1]);
    }
    assert_eq!(seen, [10, 100]);
}

#[test]
fn the_estate_and_a_direct_call_plan_the_same_change() {
    let journal = Journal::new("direct");
    let edge = device(POOL);
    let estate = estate(&[("a", &edge)], &journal.0);
    let call = Call::new();
    let stages = service(&[("edge", None)]).stages(&canary()).unwrap();
    let control = Ratios { pool: POOL };
    let mut direct = estate.adaptor().device("a").unwrap().transaction(None);
    for edit in control.edits("edge", "a", 1_000).unwrap() {
        direct.push(edit);
    }
    direct.load(&call).unwrap();
    let mut tx = draft(&estate, &stages[0], &on(&["a"]), control);
    let (_, preview) = tx.preview(&call).unwrap().pop().unwrap();
    let direct = direct.preview();
    assert_eq!(preview.units, direct.units);
    assert_eq!(preview.inverse(), direct.inverse());
    assert_eq!(edge.state().commits, 0);
}

#[test]
fn a_delegated_folder_limits_the_control_and_a_wider_one_exposes_nothing() {
    const SHARED: &str = "/Shared/release";
    let journal = Journal::new("delegated");
    let edge = device(POOL);
    let shared = device(SHARED).state().pools.remove(SHARED).unwrap();
    edge.state().pools.insert(SHARED.into(), shared);
    edge.add_user("bundle", "none", "P", "manager");
    let exchange = Connection::exchange(edge.clone()).with_account("bundle");
    let adaptor = Adaptor::open(
        [("a", RestDriver::new(exchange))],
        Providers::journal(&journal.0).unwrap(),
    )
    .unwrap();
    let estate = Estate::new(adaptor, vec![]);
    let call = Call::new();
    let stages = service(&[("edge", None)]).stages(&canary()).unwrap();

    // The account can read the shared table. That does not qualify a write.
    let mut wide = draft(&estate, &stages[0], &on(&["a"]), Ratios { pool: SHARED });
    let error = wide.commit(&call).unwrap_err();
    assert_eq!(error.problem().class, Class::Denied, "{error}");
    assert_eq!(edge.state().commits, 0);

    let place = Stage {
        name: "stage-2".into(),
        devices: vec!["a".into()],
    };
    let mut own = estate.transaction("checkout-v2", &place);
    let stage = TrafficStage {
        name: "stage-2".into(),
        ..stages[0].clone()
    };
    let control = Arc::new(Ratios { pool: POOL });
    own.use_traffic_stage(&stage, &on(&["a"]), control).unwrap();
    own.commit(&call).unwrap();
    assert_eq!(weights(&edge, POOL), [90, 10]);
    assert_eq!(weights(&edge, SHARED), [100, 0]);
}

#[test]
fn a_dns_that_cannot_tell_the_revisions_apart_is_not_a_control() {
    let view = service(&[
        ("dns", Some("the two revisions have one address")),
        ("edge", None),
    ]);
    let everywhere = view.stages(&Strategy::BlueGreen).unwrap_err();
    assert!(matches!(everywhere, ReleaseError::Excluded { scope, .. } if scope == "dns"));
    // The strategy of the customer moves the traffic at the edge only.
    let stages = view.stages(&CanaryAndBack).unwrap();
    assert!(stages.iter().all(|stage| stage.shares.len() == 1));
    assert!(stages[2].promotion);
}

#[test]
fn a_new_process_resolves_the_stage_and_continues_from_its_record() {
    let journal = Journal::new("restart");
    let peers = [device(POOL), device(POOL)];
    let names = [("a", &peers[0]), ("b", &peers[1])];
    let scopes = on(&["a", "b"]);
    let call = Call::new();
    let stages = service(&[("edge", None)]).stages(&canary()).unwrap();

    let first = estate(&names, &journal.0);
    let mut tx = draft(&first, &stages[0], &scopes, Ratios { pool: POOL });
    let id = tx.id();
    let prepared = tx.prepare(&call).unwrap();
    // The reply of the first switch is lost, and the process stops.
    peers[0].fault("PATCH", "/mgmt/tm/transaction/", true);
    assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));
    assert_eq!(weights(&peers[1], POOL), [100, 0]);
    drop((tx, first));
    let sent = peers[0].state().commits;

    let second = estate(&names, &journal.0);
    let status = second.recover(&call).unwrap().remove(0);
    assert_eq!(status.state, EstateState::Committed);
    assert_eq!(
        peers[0].state().commits,
        sent,
        "the switch is not sent again"
    );
    assert_eq!(weights(&peers[1], POOL), [90, 10]);
    let record = second.status(&id).unwrap().release_stage.unwrap();
    assert_eq!(
        (record.number, record.control.as_str()),
        (1, "acme/ratios-1")
    );
    assert_eq!(record.shares["edge"], (0, 1_000));

    // The next stages start from the share in the record.
    let mut view = service(&[("edge", None)]);
    view.scopes.get_mut("edge").unwrap().green = record.shares["edge"].1;
    let rest = [StageIntent {
        name: "stage-2".into(),
        green: [("edge".into(), FULL)].into(),
    }];
    let next = view.stages(rest.as_slice()).unwrap().remove(0);
    assert_eq!(next.shares, stages[1].shares);
    draft(&second, &next, &scopes, Ratios { pool: POOL })
        .commit(&call)
        .unwrap();
    assert_eq!(peers.each_ref().map(|p| weights(p, POOL)), [[0, 100]; 2]);
}

#[test]
fn a_stage_refuses_a_share_that_it_did_not_plan_for() {
    let journal = Journal::new("share");
    let peers = [device(POOL), device(POOL)];
    let estate = estate(&[("a", &peers[0]), ("b", &peers[1])], &journal.0);
    let scopes = on(&["a", "b"]);
    let call = Call::new();
    let stages = service(&[("edge", None)]).stages(&canary()).unwrap();
    // The first stage did not run.
    let mut early = draft(&estate, &stages[1], &scopes, Ratios { pool: POOL });
    assert_eq!(
        code(&early.preview(&call).unwrap_err()),
        "bigip.release.changed"
    );
    assert_eq!(
        code(&early.commit(&call).unwrap_err()),
        "bigip.release.changed"
    );
    // An operator changed one peer after the preview.
    let mut tx = draft(&estate, &stages[0], &scopes, Ratios { pool: POOL });
    tx.preview(&call).unwrap();
    peers[1].operator_edit(POOL, GREEN, Some(70), Some("user-enabled"));
    assert_eq!(
        code(&tx.commit(&call).unwrap_err()),
        "bigip.release.changed"
    );
    assert_eq!((peers[0].state().commits, peers[1].state().commits), (0, 0));
}

/// Declares one object, and changes another one.
struct Sly;

impl TrafficControl for Sly {
    fn version(&self) -> String {
        "acme/sly-1".into()
    }

    fn resources(&self, _: &str, _: &str) -> Result<Vec<ObjectRef>, Problem> {
        Ok(vec![pool("/P/other")])
    }

    fn edits(&self, scope: &str, authority: &str, green: u16) -> Result<Vec<Edit>, Problem> {
        Ratios { pool: POOL }.edits(scope, authority, green)
    }

    fn share(&self, _: &str, _: &str, _: &[&Observation]) -> Option<u16> {
        Some(0)
    }
}

#[test]
fn a_stage_needs_each_peer_and_only_the_declared_objects() {
    let journal = Journal::new("declared");
    let edge = device(POOL);
    let estate = estate(&[("a", &edge), ("b", &edge)], &journal.0);
    let stages = service(&[("edge", None)]).stages(&canary()).unwrap();
    let place = |devices: &[&str]| Stage {
        name: "stage-1".into(),
        devices: devices.iter().map(|name| (*name).to_owned()).collect(),
    };
    let refused = |devices: &[&str], scopes: &TrafficScopes, control: Arc<dyn TrafficControl>| {
        let mut tx = estate.transaction("checkout-v2", &place(devices));
        let error = tx
            .use_traffic_stage(&stages[0], scopes, control)
            .unwrap_err();
        assert_eq!(code(&error), "bigip.estate.violations");
        error.to_string()
    };
    let both = on(&["a", "b"]);
    let ratios = || Arc::new(Ratios { pool: POOL });
    assert!(refused(&["a"], &both, ratios()).contains("exactly the devices a, b"));
    assert!(refused(&["a"], &TrafficScopes::new(), ratios()).contains("no device moves"));
    assert!(refused(&["a", "b"], &both, Arc::new(Sly)).contains("did not declare"));
}

/// Two edge devices of the service, and an egress pair of another team.
const SITE: &str = "\
estate site
device a -labels {tier edge peer a}
device b -labels {tier edge peer b}
device egress-1 -labels {tier egress}
role edge -labels {tier edge} -count 2
role egress -labels {tier egress} -management static
link edge egress
";

/// The listener is adopted. The WAF policy, its rule and the egress addresses
/// belong to other teams.
const BORROWS: &str = "
version: 1
application: checkout
owner: payments
dimensions:
  peer: {from: inventory}
components:
  web:
    kind: ltm/virtual
    role: edge
    for_each: [peer]
    name: /P/web
    spec: {description: v2}
    bridges:
      - {to: protection, through: ltm/policy/rules, name: /Security/routing, entry: waf}
  protection:
    kind: asm/policy
    management: borrowed
    name: /Security/protection
  egress:
    kind: ltm/snatpool
    role: egress
    management: borrowed
    name: /Common/egress
";

#[test]
fn the_service_borrows_the_policy_of_another_team_and_an_egress_path() {
    let journal = Journal::new("borrows");
    let peers = [device(POOL), device(POOL)];
    for peer in &peers {
        peer.add_listener("/P/web", "192.0.2.10:443");
        peer.add_waf_policy_at("w1", "/Security/protection", &serde_json::json!({}));
        peer.add_ltm_policy("/Security/routing", &[("waf", "0", "/Security/protection")]);
        peer.protect_virtual("/P/web", "/Security/routing");
    }
    let egress = Device::default();
    let estate = estate(
        &[("a", &peers[0]), ("b", &peers[1]), ("egress-1", &egress)],
        &journal.0,
    );
    let call = Call::new();

    // The owner adopts one field of the listener.
    let web = ObjectRef::new("ltm/virtual", "/P/web");
    let adoption = Adoption {
        owner: "payments".into(),
        managed: vec!["description".into()],
        actor: "engineer".into(),
        approval: "fixture".into(),
    };
    for name in ["a", "b"] {
        let device = estate.adaptor().device(name).unwrap();
        device
            .adopt(&call, std::slice::from_ref(&web), &adoption, None)
            .unwrap();
    }

    let site = Definition::from_text(SITE, &Functions::new()).unwrap();
    let demand = Demand::new("checkout", ["edge", "egress"]);
    let placement = site.snapshot([]).unwrap().place(&demand).unwrap();
    let authority = |name: &str| (name.to_owned(), name.to_owned());
    let authorities: PlacementAuthorities = [
        ("edge".into(), [authority("a"), authority("b")].into()),
        ("egress".into(), [authority("egress-1")].into()),
    ]
    .into();
    let compile = |text: &str| {
        compile_for_placement(&Document::parse(text).unwrap(), &placement, &authorities)
    };
    // No component of the service can change the egress device.
    let own = BORROWS.replace(
        "    management: borrowed\n    name: /Common/egress",
        "    name: /Common/egress",
    );
    let error = compile(&own).unwrap_err();
    assert!(
        error.message.contains("the role egress is static"),
        "{error}"
    );
    let workloads = compile(BORROWS).unwrap();

    let commit = |request: &str| {
        let devices = ["egress-1", "a", "b"].map(str::to_owned).into();
        let stage = Stage {
            name: "prepare".into(),
            devices,
        };
        let mut tx = estate.transaction(request, &stage);
        tx.use_workload(&workloads).unwrap();
        tx.commit(&call)
    };
    let commits = || peers.each_ref().map(|peer| peer.state().commits);

    // Without the egress path, or without the rule of the WAF policy on one
    // peer, no device changes.
    let error = commit("no-egress").unwrap_err();
    assert_eq!(code(&error), "bigip.preview.absent");
    egress.state().replies.insert(
        "/mgmt/tm/ltm/snatpool/~Common~egress".into(),
        serde_json::json!({
            "kind": "tm:ltm:snatpool:snatpoolstate", "name": "egress", "partition": "Common",
            "fullPath": "/Common/egress", "generation": 3, "members": ["/Common/198.51.100.9"],
        }),
    );
    let rule = |waf: &str| peers[1].add_ltm_policy("/Security/routing", &[("waf", "0", waf)]);
    rule("/Security/other");
    let error = commit("no-rule").unwrap_err();
    assert_eq!(code(&error), "bigip.preview.absent");
    assert_eq!(commits(), [0, 0]);
    rule("/Security/protection");

    commit("checkout-v2").unwrap();
    let scopes = on(&["a", "b"]);
    for stage in service(&[("edge", None)]).stages(&canary()).unwrap() {
        draft(&estate, &stage, &scopes, Ratios { pool: POOL })
            .commit(&call)
            .unwrap();
    }
    for peer in &peers {
        assert_eq!(weights(peer, POOL), [0, 100]);
        let state = peer.state();
        assert_eq!(state.virtual_fields["/P/web"]["description"], "v2");
        assert_eq!(state.listeners["/P/web"].destination, "192.0.2.10:443");
        assert!(state.log.iter().all(|(method, path)| {
            method == "GET" || !(path.contains("~Security~") || path.contains("/asm/"))
        }));
    }
    assert!(egress.state().log.iter().all(|(method, _)| method == "GET"));
}

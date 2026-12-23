// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use super::*;
use bigip_orchestrator::application::{
    Error, GateDecision, Ingress, Progress, Release, ReleaseStrategy, ReleaseView, Rollout, Scope,
    Stage, StageIntent, Strategy,
};

fn release(rollout: Strategy) -> Release {
    let mut topology = manifest();
    let mut ingress = BTreeMap::new();
    for site in &topology.sites {
        let listener = topology
            .objects
            .iter_mut()
            .find(|object| object.id == site.listener)
            .unwrap();
        let blue = listener.requires.first().unwrap().clone();
        let mut green = object(
            &blue.authority,
            "ltm/pool",
            &format!("/Common/{}-green", site.name),
            &[],
        );
        listener.desired = json!({"destination":"/Common/2026-west/[2001:db8::1%0].443"});
        green.desired = json!({"members":["/Common/Service/2001:db8::2%3.8443"]});
        listener.requires.insert(green.id.clone());
        ingress.insert(
            site.name.clone(),
            Ingress {
                listener: site.listener.clone(),
                blue,
                green: green.id.clone(),
            },
        );
        topology.objects.push(green);
    }
    for ingress in ingress.values() {
        let blue = topology
            .objects
            .iter_mut()
            .find(|object| object.id == ingress.blue)
            .unwrap();
        blue.desired = json!({"members":["/Common/Service/192.0.2.21"]});
    }
    Release {
        topology,
        blue_revision: "blue-v1".into(),
        green_revision: "green-v2".into(),
        ingress,
        rollout,
        serving: BTreeMap::new(),
    }
}

fn initialise(stage: &Stage, backend: &mut Fixture) {
    let plan = serde_json::to_value(&stage.estate).unwrap();
    for step in stage.estate.steps() {
        let id = &step.object.id;
        let baseline = plan["baselines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|baseline| baseline["ingress"] == json!(id));
        let value = baseline.map_or_else(
            || step.object.desired.clone(),
            |baseline| baseline["value"].clone(),
        );
        backend.values.insert(
            id.clone(),
            Observation::Present {
                revision: "baseline".into(),
                owner: Some("checkout".into()),
                value,
                restorable: true,
            },
        );
    }
}

fn green(backend: &Fixture, ingress: &Ingress) -> u64 {
    let Observation::Present { value, .. } = &backend.values[&ingress.listener] else {
        panic!("listener is missing");
    };
    value["traffic_allocation"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["target"] == json!(ingress.green))
        .unwrap()["basis_points"]
        .as_u64()
        .unwrap()
}

#[test]
fn blue_green_promotes_and_rolls_back_without_writing_to_dependencies() {
    let release = release(Strategy::BlueGreen);
    let ingress = release.ingress.clone();
    let stages = release.plan().unwrap();
    let [stage] = stages.as_slice() else {
        panic!("expected one promotion");
    };
    assert!(stage.promotion);
    let mut backend = Fixture::default();
    initialise(stage, &mut backend);
    let mut journal = Journal::new(&stage.estate);
    let mut store = Store::default();
    VirtualTransaction::new(&stage.estate, &mut backend, &mut store)
        .apply(&mut journal)
        .unwrap();
    assert_eq!(journal.mode(), Mode::Complete);
    assert_eq!(green(&backend, &ingress["east"]), 10_000);
    assert_eq!(green(&backend, &ingress["west"]), 10_000);
    assert_eq!(backend.writes.len(), 2);
    VirtualTransaction::new(&stage.estate, &mut backend, &mut store)
        .apply(&mut journal)
        .unwrap();
    assert_eq!(backend.writes.len(), 2);

    backend.fail_drain = true;
    let pending = VirtualTransaction::new(&stage.estate, &mut backend, &mut store)
        .rollback(&mut journal)
        .unwrap();
    assert_eq!(pending.len(), 2);
    assert_eq!(green(&backend, &ingress["east"]), 0);
    assert_eq!(green(&backend, &ingress["west"]), 0);
    backend.fail_drain = false;
    let pending = VirtualTransaction::new(&stage.estate, &mut backend, &mut store)
        .rollback(&mut journal)
        .unwrap();
    assert_eq!(pending, []);
    assert_eq!(journal.mode(), Mode::RolledBack);
    assert_eq!(backend.writes.len(), 4);
    assert!(backend.writes.iter().all(|(id, _)| id.is("ltm/virtual")));
}

#[test]
fn canary_promotion_failure_restores_the_last_allocation() {
    let release = release(Strategy::Canary {
        stages: vec![
            BTreeMap::from([("east".into(), 500)]),
            BTreeMap::from([("east".into(), 10_000), ("west".into(), 10_000)]),
        ],
    });
    let ingress = release.ingress.clone();
    let stages = release.plan().unwrap();
    let [canary, promotion] = stages.as_slice() else {
        panic!("expected canary and promotion");
    };
    assert!(!canary.promotion);
    assert!(promotion.promotion);
    assert_eq!(canary.allocations.len(), 1);
    let mut backend = Fixture::default();
    initialise(promotion, &mut backend);
    initialise(canary, &mut backend);
    let mut journal = Journal::new(&canary.estate);
    let mut store = Store::default();
    VirtualTransaction::new(&canary.estate, &mut backend, &mut store)
        .apply(&mut journal)
        .unwrap();
    assert_eq!(green(&backend, &ingress["east"]), 500);
    assert_eq!(green(&backend, &ingress["west"]), 0);

    let mut journal = journal.roll_forward(&promotion.estate).unwrap();
    backend.fail = Some(ingress["west"].listener.clone());
    let result =
        VirtualTransaction::new(&promotion.estate, &mut backend, &mut store).apply(&mut journal);
    assert!(matches!(result, Err(DeployError::ApplyFailed { pending, .. }) if pending.is_empty()));
    assert_eq!(journal.mode(), Mode::RolledBack);
    assert_eq!(green(&backend, &ingress["east"]), 500);
    assert_eq!(green(&backend, &ingress["west"]), 0);
    assert!(backend.writes.last().unwrap().1);
}

#[test]
fn stale_promotion_is_blocked_before_any_scope_changes() {
    let release = release(Strategy::Canary {
        stages: vec![
            BTreeMap::from([("east".into(), 500)]),
            BTreeMap::from([("east".into(), 10_000), ("west".into(), 10_000)]),
        ],
    });
    let stages = release.plan().unwrap();
    let mut backend = Fixture::default();
    initialise(&stages[1], &mut backend);
    initialise(&stages[0], &mut backend);
    let promotion = &stages[1].estate;
    let mut journal = Journal::new(promotion);
    let mut store = Store::default();
    assert!(
        VirtualTransaction::new(promotion, &mut backend, &mut store)
            .apply(&mut journal)
            .is_err()
    );
    assert_eq!(backend.writes, []);
}

#[test]
fn rejects_incomplete_canary_and_non_distinct_deployments() {
    let incomplete = release(Strategy::Canary {
        stages: vec![
            BTreeMap::from([("east".into(), 500)]),
            BTreeMap::from([("east".into(), 10_000)]),
        ],
    });
    assert!(incomplete.plan().is_err());
    let mut repeated = release(Strategy::BlueGreen);
    let east = repeated.ingress.get_mut("east").unwrap();
    east.green = east.blue.clone();
    assert!(repeated.plan().is_err());
}

#[test]
fn equivalent_endpoint_spellings_use_typed_readback_and_bad_values_block() {
    let release = release(Strategy::BlueGreen);
    let ingress = release.ingress["east"].clone();
    let stage = release.plan().unwrap().pop().unwrap();
    let mut backend = Fixture::default();
    initialise(&stage, &mut backend);
    let Observation::Present { value, .. } = backend.values.get_mut(&ingress.listener).unwrap()
    else {
        panic!("expected a serving listener");
    };
    assert_eq!(
        value["destination"],
        "/Common/2026-west/[2001:db8::1%0]:443"
    );
    value["destination"] = "/Common/2026-west/2001:0db8::1%0.443".into();
    let Observation::Present { value, .. } = backend.values.get_mut(&ingress.green).unwrap() else {
        panic!("expected a prepared pool");
    };
    value["members"] = json!(["/Common/Service/2001:0db8::2%3.8443"]);
    let mut journal = Journal::new(&stage.estate);
    let mut store = Store::default();
    VirtualTransaction::new(&stage.estate, &mut backend, &mut store)
        .apply(&mut journal)
        .unwrap();
    assert_eq!(green(&backend, &ingress), 10_000);
    assert_eq!(backend.writes.len(), 2);

    initialise(&stage, &mut backend);
    let Observation::Present { value, .. } = backend.values.get_mut(&ingress.listener).unwrap()
    else {
        panic!("expected a serving listener");
    };
    value["destination"] = "/Common/2026-west/[2001:db8::1]:443".into();
    let mut journal = Journal::new(&stage.estate);
    backend.writes.clear();
    assert!(
        VirtualTransaction::new(&stage.estate, &mut backend, &mut store)
            .apply(&mut journal)
            .is_err()
    );
    assert_eq!(backend.writes, []);
}

#[test]
fn malformed_pool_member_prevents_rollout_planning() {
    let mut release = release(Strategy::BlueGreen);
    let green = &release.ingress["east"].green;
    let pool = release
        .topology
        .objects
        .iter_mut()
        .find(|object| &object.id == green)
        .unwrap();
    pool.desired = json!({"members":["2001:db8::2%3:8443"]});
    assert!(release.plan().unwrap_err().to_string().contains(".members"));
}

#[test]
fn resumed_canary_waits_for_approval_and_rejection_restores_blue() {
    let release = release(Strategy::Canary {
        stages: vec![
            BTreeMap::from([("east".into(), 500)]),
            BTreeMap::from([("east".into(), 10_000), ("west".into(), 10_000)]),
        ],
    });
    let ingress = release.ingress.clone();
    let mut rollout = Rollout::new(release.clone()).unwrap();
    let mut backend = Fixture::default();
    initialise(&rollout.stages()[1], &mut backend);
    initialise(&rollout.stages()[0], &mut backend);
    let mut store = Store {
        fail_at_complete: true,
        ..Store::default()
    };
    assert!(matches!(
        rollout.advance(&mut backend, &mut store, GateDecision::Approve),
        Err(DeployError::Storage(_))
    ));
    assert_eq!(rollout.mode(), Mode::Apply);
    assert_eq!(rollout.current_stage().number, 1);
    store.fail_at_complete = false;
    assert_eq!(
        rollout
            .advance(&mut backend, &mut store, GateDecision::Approve)
            .unwrap(),
        Progress::Verified
    );
    assert_eq!(backend.writes.len(), 1);
    let journal = serde_json::from_slice(store.saved.as_deref().unwrap()).unwrap();
    let mut rollout = Rollout::new(release).unwrap().resume(journal).unwrap();
    assert_eq!(rollout.current_stage().number, 1);
    assert_eq!(
        rollout
            .advance(&mut backend, &mut store, GateDecision::Hold)
            .unwrap(),
        Progress::Held
    );
    assert_eq!(green(&backend, &ingress["east"]), 500);
    assert_eq!(backend.writes.len(), 1);
    assert_eq!(
        rollout
            .advance(&mut backend, &mut store, GateDecision::Reject)
            .unwrap(),
        Progress::RolledBack
    );
    assert_eq!(green(&backend, &ingress["east"]), 0);
    assert_eq!(green(&backend, &ingress["west"]), 0);
    assert_eq!(backend.writes.len(), 2);
}

/// Moves one site after the other, with a canary in each one.
struct SiteBySite(u16);

impl ReleaseStrategy for SiteBySite {
    fn stages(&self, view: &ReleaseView) -> Result<Vec<StageIntent>, Error> {
        let open = view.scopes.iter().filter(|(_, s)| s.excluded.is_none());
        Ok(open
            .flat_map(|(name, scope)| {
                let shares = [self.0, 10_000].into_iter();
                let shares = shares.filter(|share| *share > scope.green);
                shares.map(move |share| StageIntent {
                    name: format!("{name}-{share}"),
                    green: [(name.clone(), share)].into(),
                })
            })
            .collect())
    }
}

#[test]
fn a_strategy_of_the_user_moves_and_restores_traffic_as_a_built_in_one() {
    let mut release = release(Strategy::BlueGreen);
    // East is at a split before the release starts.
    release.serving.insert("east".into(), 500);
    let ingress = release.ingress.clone();
    let mut rollout = Rollout::with_strategy(&release, &SiteBySite(500)).unwrap();
    let names: Vec<_> = rollout.stages().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["east-10000", "west-500", "west-10000"]);
    let promotions: Vec<_> = rollout.stages().iter().map(|s| s.promotion).collect();
    assert_eq!(promotions, [false, false, true]);

    let mut backend = Fixture::default();
    initialise(&rollout.stages()[1], &mut backend);
    initialise(&rollout.stages()[0], &mut backend);
    let mut store = Store::default();
    for _ in 0..2 {
        rollout
            .advance(&mut backend, &mut store, GateDecision::Approve)
            .unwrap();
    }
    assert_eq!(green(&backend, &ingress["east"]), 10_000);
    assert_eq!(green(&backend, &ingress["west"]), 500);
    rollout
        .advance(&mut backend, &mut store, GateDecision::Reject)
        .unwrap();
    assert_eq!(green(&backend, &ingress["west"]), 0);
    assert_eq!(green(&backend, &ingress["east"]), 10_000);
}

#[test]
fn a_stage_of_a_strategy_is_checked_before_it_can_run() {
    let scope = |excluded: Option<&str>| Scope {
        granularity: 100,
        excluded: excluded.map(str::to_owned),
        ..Scope::default()
    };
    let view = ReleaseView {
        application: "checkout".into(),
        scopes: [
            (
                "dns".to_owned(),
                scope(Some("the two cohorts have one address")),
            ),
            ("edge".to_owned(), scope(None)),
        ]
        .into(),
        ..ReleaseView::default()
    };
    let refused = |stages: &[(&str, &str, u16)]| {
        let stages: Vec<_> = stages
            .iter()
            .map(|(name, scope, share)| StageIntent {
                name: (*name).to_owned(),
                green: [((*scope).to_owned(), *share)].into(),
            })
            .collect();
        view.stages(stages.as_slice()).unwrap_err().to_string()
    };
    assert_eq!(
        refused(&[("one", "dns", 500)]),
        "traffic cannot move at dns: the two cohorts have one address"
    );
    assert!(refused(&[("one", "edge", 550)]).contains("its smallest change is 100"));
    assert!(refused(&[("one", "edge", 10_100)]).contains("within 10000"));
    assert!(refused(&[("one", "lab", 500)]).contains("unknown ingress scope"));
    assert!(refused(&[("one", "edge", 500), ("one", "edge", 600)]).contains("own name"));
    assert!(refused(&[("one", "edge", 500), ("two", "edge", 500)]).contains("must change"));
    assert!(refused(&[]).contains("1 to 1000 stages"));
    // The built-in strategy does not leave out a scope that it cannot use.
    assert!(matches!(
        view.stages(&Strategy::BlueGreen),
        Err(Error::Excluded { .. })
    ));
    // A strategy of the user can, and it can go back.
    let steps = [500, 200, 10_000].map(|share| StageIntent {
        name: format!("edge-{share}"),
        green: [("edge".to_owned(), share)].into(),
    });
    let stages = view.stages(steps.as_slice()).unwrap();
    assert_eq!(stages[1].shares["edge"].before, 500);
    assert!(stages[2].promotion);
}

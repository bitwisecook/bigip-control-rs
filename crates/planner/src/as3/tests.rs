// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_object::{FieldState, Origin, Provenance};
use serde_json::json;

use super::*;
use crate::plan;

fn change(effect: Effect, kind: &str, path: &str, properties: &[&str]) -> ObjectChange {
    ObjectChange {
        effect,
        kind: kind.into(),
        path: path.into(),
        properties: properties.iter().map(|one| (*one).into()).collect(),
    }
}

fn pool(effect: Effect) -> ObjectChange {
    change(effect, "ltm pool", "/Shop/A1/web", &["members"])
}

fn review(lock_key: Option<&str>, changes: Vec<ObjectChange>, drift: Vec<ObjectChange>) -> Review {
    Review {
        version: "3.56.0-10".into(),
        lock_key: lock_key.map(Into::into),
        changes,
        drift,
    }
}

fn request(action: Action, review: Review) -> Request {
    Request {
        action,
        review: Some(review),
    }
}

fn deploy(review: Review) -> Request {
    request(Action::Deploy(json!({"class": "ADC", "id": "new"})), review)
}

fn known(declaration: Option<Json>) -> Stored {
    Stored {
        partition: true,
        lock_key: Some("key-1".into()),
        declaration,
    }
}

fn planned(found: Option<&Stored>, request: &Request) -> Plan {
    let key = key("Shop").unwrap();
    let provenance = Provenance {
        source: "rest".into(),
        revision: None,
        complete: true,
    };
    let mut baseline = Observation::present("lab", key.clone(), provenance);
    match found {
        None => baseline.presence = Presence::Absent,
        Some(found) => {
            let state = Value::Text(json!(found).to_string().into());
            let state = FieldState::Known {
                value: state,
                origin: Origin::Explicit,
            };
            baseline.fields.insert(STATE.into(), state);
        }
    }
    plan(
        &BTreeMap::from([(key.clone(), baseline)]),
        &[request.edit(key)],
    )
}

fn inverse(plan: &Plan) -> Option<Request> {
    let [operation] = plan.operations.as_slice() else {
        panic!("{plan:?}");
    };
    let back = Operation {
        change: operation.inverse.clone(),
        ..operation.clone()
    };
    of_operation(&back)
}

#[test]
fn a_tenant_is_a_partition_that_as3_can_own() {
    assert_eq!(tenant(&key("Shop").unwrap()), Some("Shop"));
    for name in ["", "Common", "a/b", "a b", "a\n"] {
        assert_eq!(key(name), None, "{name:?}");
    }
    let common = ObjectRef::new(KIND, "/Common");
    assert_eq!(tenant(&common), None);
}

#[test]
fn the_undo_of_a_first_deployment_is_a_removal() {
    let request = deploy(review(None, vec![pool(Effect::Create)], vec![]));
    let plan = planned(None, &request);
    assert_eq!((plan.blockers.len(), plan.irreversible.len()), (0, 0));
    assert_eq!(of_operation(&plan.operations[0]), Some(request));
    let back = inverse(&plan).unwrap();
    assert_eq!((back.action, back.review), (Action::Remove, None));
}

#[test]
fn the_undo_of_a_change_and_of_a_removal_is_the_stored_declaration() {
    let old = json!({"class": "ADC", "id": "old"});
    let found = known(Some(old.clone()));
    let same = review(Some("key-1"), vec![pool(Effect::Change)], vec![]);
    for request in [deploy(same.clone()), request(Action::Remove, same)] {
        let plan = planned(Some(&found), &request);
        assert_eq!((plan.blockers.len(), plan.irreversible.len()), (0, 0));
        let back = inverse(&plan).unwrap();
        assert_eq!(back.action, Action::Restore(old.clone()));
        // The device has to compare the undo too.
        let blocked = planned(Some(&found), &back);
        assert_eq!(
            blocked.blockers[0].code,
            "bigip.preview.incomplete-baseline"
        );
    }
}

#[test]
fn a_secret_in_the_stored_declaration_or_a_change_by_hand_has_no_undo() {
    let old = known(Some(json!({"class": "ADC"})));
    let secret = change(
        Effect::Change,
        "ltm monitor http",
        "/Shop/A1/mon",
        &["password"],
    );
    let by_hand = change(Effect::Delete, "ltm rule", "/Shop/A1/by_hand", &[]);
    let of = |found: &Stored, drift| {
        let review = review(Some("key-1"), vec![pool(Effect::Change)], drift);
        planned(Some(found), &deploy(review))
    };
    let plan = of(&old, vec![secret, by_hand]);
    assert_eq!(inverse(&plan), None);
    let [problem] = plan.irreversible.as_slice() else {
        panic!("{plan:?}");
    };
    assert!(problem.message.contains("ltm rule /Shop/A1/by_hand"));
    assert!(!problem.message.contains("mon"));

    let plan = of(&known(None), vec![]);
    assert_eq!(inverse(&plan), None);
    assert!(plan.irreversible[0].message.contains("has a secret"));
}

#[test]
fn a_partition_of_another_owner_names_each_object_that_goes() {
    let found = Stored {
        partition: true,
        ..Stored::default()
    };
    let changes = vec![pool(Effect::Create), pool(Effect::Delete)];
    let plan = planned(Some(&found), &deploy(review(None, changes, vec![])));
    let texts: Vec<_> = plan.irreversible.iter().map(|one| &one.message).collect();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains("the partition /Shop is there"));
    assert!(texts[1].contains("AS3 deletes ltm pool /Shop/A1/web"));

    let removal = request(Action::Remove, review(None, vec![], vec![]));
    let plan = planned(Some(&found), &removal);
    assert_eq!(plan.blockers[0].code, "bigip.preview.state");
}

#[test]
fn a_change_outside_the_partition_is_refused_but_not_a_shared_node() {
    let node = change(Effect::Create, "ltm node", "/Common/192.0.2.11", &[]);
    let of = |one| planned(None, &deploy(review(None, vec![one], vec![])));
    assert_eq!(of(node).blockers, vec![]);
    for path in ["/Shop2/A1/web", "/Common/web"] {
        let plan = of(change(Effect::Change, "ltm pool", path, &[]));
        assert_eq!(plan.blockers[0].code, "bigip.ownership.other", "{path}");
        assert_eq!(plan.operations, vec![]);
    }
}

#[test]
fn a_changed_declaration_needs_a_new_comparison() {
    let old = review(Some("key-0"), vec![pool(Effect::Change)], vec![]);
    let plan = planned(Some(&known(None)), &deploy(old));
    assert_eq!(plan.blockers[0].code, "bigip.preview.changed");
    assert_eq!(plan.blockers[0].class, Class::Stale);
}

#[test]
fn nothing_to_do_makes_no_request() {
    let same = deploy(review(Some("key-1"), vec![], vec![]));
    assert_eq!(planned(Some(&known(None)), &same), Plan::default());
    let gone = Request {
        action: Action::Remove,
        review: None,
    };
    assert_eq!(planned(None, &gone), Plan::default());
}

#[test]
fn two_tenants_are_two_operations_and_one_tenant_has_one_request() {
    let request = deploy(review(None, vec![], vec![]));
    let edits: Vec<_> = ["Shop", "Bank"]
        .iter()
        .map(|name| request.edit(key(name).unwrap()))
        .collect();
    let plan = super::plan(&BTreeMap::new(), &edits);
    assert_eq!(plan.requirements.len(), 2);
    let twice = [edits[0].clone(), edits[0].clone()];
    let plan = super::plan(&BTreeMap::new(), &twice);
    assert_eq!(plan.blockers[0].code, "bigip.preview.path");
    let other = Edit::Delete {
        key: key("Shop").unwrap(),
    };
    let plan = super::plan(&BTreeMap::new(), &[other]);
    assert_eq!(plan.blockers[0].code, "bigip.preview.path");
}

#[test]
fn an_object_is_in_the_partition_of_its_tenant() {
    let of = |kind: &str, name: &str| {
        let found = partition_of(&ObjectRef::new(kind, name))?;
        tenant(&found).map(str::to_owned)
    };
    for (kind, name) in [
        ("ltm/pool", "/Shop/A1/web"),
        ("ltm/pool", "/Shop/web"),
        ("auth/partition", "Shop"),
        ("sys/folder", "/Shop"),
    ] {
        assert_eq!(of(kind, name).as_deref(), Some("Shop"), "{kind} {name}");
    }
    for (kind, name) in [
        ("ltm/pool", "/Common/web"),
        ("auth/partition", "Common"),
        ("sys/provision", "/ltm"),
        ("sys/db", "ui.advisory.enabled"),
        (KIND, "/Shop"),
    ] {
        assert_eq!(of(kind, name), None, "{kind} {name}");
    }
    let pool = ObjectRef::new("ltm/pool", "/Shop/web");
    let member = pool.part("ltm/pool/members", "/Other/web1:80");
    assert_eq!(partition_of(&member), key("Shop"));
}

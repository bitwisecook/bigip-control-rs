// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The revert of a run with an apply cycle: the inverse of every committed
//! unit, with its own apply, through the public transaction.

use bigip_control::blocking::{self, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::{Connection, HttpRequest};
use bigip_control::{Call, Error, ObjectRef, Value};
use bigip_transport::HttpExchange as _;
use bigip_transport_fixture::{Device, Point};
use serde_json::json;

const PROFILE: &str = "/P/portal";
const ENTRY: &str = "/P/portal_ent";
const WAF: &str = "/P/wp";

fn open(device: &Device) -> Result<blocking::Adaptor, Error> {
    blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )
}

#[test]
fn the_revert_of_an_access_store_and_apply_restores_and_applies_again() -> Result<(), Error> {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(PROFILE, "/P/portal_ap", &[(ENTRY, "Start")]);
    let adaptor = open(&device)?;
    let call = Call::new();
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    let mut tx = adaptor.device("east-a")?.transaction(Some("caption-1"));
    tx.set(&item, &["caption"], Value::Text("Begin".into()));
    let outcome = tx.commit(&call)?;
    assert!(outcome.is_committed());
    assert_eq!(device.state().access_objects.items[ENTRY], "Begin");
    assert_eq!(device.state().access[PROFILE], 5);

    let reverted = outcome.revert(&call)?;
    assert!(reverted.is_committed());
    let request = format!("revert-{}", outcome.run().id());
    assert_eq!(reverted.run().id(), bigip_execution::run_id(&request));
    let state = device.state();
    assert_eq!(state.access_objects.items[ENTRY], "Start");
    assert_eq!(state.access[PROFILE], 6, "the revert applies too");
    assert!(state.access_objects.unapplied.is_empty());
    Ok(())
}

#[test]
fn a_waf_change_and_its_revert_each_go_in_one_bulk_task() -> Result<(), Error> {
    let device = Device::default();
    device.add_waf_policy_at("wpid", WAF, &json!({"enforcementMode": "blocking"}));
    device
        .state()
        .waf
        .by_id
        .get_mut("wpid")
        .unwrap()
        .parts
        .insert(
            "urls".into(),
            vec![json!({"id": "u1", "name": "/a", "protocol": "http", "isAllowed": true, "performStaging": false})],
        );
    let adaptor = open(&device)?;
    let call = Call::new();
    let policy = ObjectRef::new("asm/policy", WAF);
    let mut tx = adaptor.device("east-a")?.transaction(Some("waf-1"));
    tx.set(
        &policy,
        &["enforcement-mode"],
        Value::Text("transparent".into()),
    );
    tx.set(
        &policy,
        &["urls", "http:/a", "perform-staging"],
        Value::Flag(true),
    );
    tx.add(
        &policy.clone().part("asm/policy/url", "https:/new"),
        [("is-allowed".to_owned(), Value::Flag(true))],
    );
    let mut outcome = tx.commit(&call)?;
    assert!(outcome.is_committed());
    {
        let mut state = device.state();
        assert_eq!(state.waf.applies, 1);
        let urls = state
            .waf
            .by_id
            .get_mut("wpid")
            .unwrap()
            .parts
            .get_mut("urls");
        let urls = urls.unwrap();
        assert_eq!(urls.len(), 2);
        urls[1]["laterSetting"] = json!({"mode": "a b"});
    }

    // The revert deletes the new URL, and a create cannot give back a
    // setting that the catalogue does not know. So the revert refuses until
    // the program accepts that, and a call that forbids it refuses anyway.
    let refused = outcome.revert(&call).expect_err("not accepted");
    assert_eq!(refused.problem().code, "bigip.qualify.irreversible");
    assert!(
        refused.problem().message.contains("laterSetting"),
        "{}",
        refused.problem().message
    );
    outcome.accept_irreversible();
    let forbidden = outcome
        .revert(&Call::new().forbid_irreversible())
        .expect_err("forbidden");
    assert_eq!(forbidden.problem().code, "bigip.call.irreversible");
    // A forbid stays, also after an accept.
    let mut forbidding = outcome.clone();
    forbidding.forbid_irreversible();
    forbidding.accept_irreversible();
    let forbidden = forbidding.revert(&call).expect_err("forbidden");
    assert_eq!(forbidden.problem().code, "bigip.call.irreversible");
    assert_eq!(device.state().waf.applies, 1, "nothing was sent");
    let reverted = outcome.revert(&call)?;
    assert!(reverted.is_committed());
    let state = device.state();
    let policy = &state.waf.by_id["wpid"];
    assert_eq!(policy.fields["enforcementMode"], "blocking");
    assert_eq!(policy.parts["urls"].len(), 1);
    assert_eq!(policy.parts["urls"][0]["performStaging"], false);
    assert!(!policy.modified);
    assert_eq!(state.waf.applies, 2);
    let bulk = state
        .log
        .iter()
        .filter(|(m, p)| m == "POST" && p == "/mgmt/tm/asm/tasks/bulk")
        .count();
    assert_eq!(bulk, 2);
    Ok(())
}

#[test]
fn a_tmsh_profile_writes_a_waf_policy_through_its_waf_carrier() -> Result<(), Error> {
    let device = Device::default();
    device.add_waf_policy_at("wpid", WAF, &json!({"enforcementMode": "blocking"}));
    let call = Call::new();
    let policy = ObjectRef::new("asm/policy", WAF);
    let change = |adaptor: &blocking::Adaptor| -> Result<_, Error> {
        let mut tx = adaptor.device("east-a")?.transaction(None);
        tx.set(
            &policy,
            &["enforcement-mode"],
            Value::Text("transparent".into()),
        );
        tx.commit(&call)
    };

    let shell = blocking::Adaptor::open(
        [(
            "east-a",
            Driver::from(TmshDriver::new(Connection::tmsh(device.clone())))
                .with_asm(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )?;
    assert!(change(&shell)?.is_committed());
    let state = device.state();
    assert_eq!(
        state.waf.by_id["wpid"].fields["enforcementMode"],
        "transparent"
    );
    assert_eq!(state.waf.applies, 1);
    drop(state);

    // Without a WAF carrier, tmsh cannot carry the bulk task.
    let bare = blocking::Adaptor::open(
        [("east-a", TmshDriver::new(Connection::tmsh(device.clone())))],
        Providers::in_memory(),
    )?;
    let refused = change(&bare).err().map(|e| e.problem().class);
    assert!(refused.is_some(), "a tmsh profile alone refuses");
    Ok(())
}

#[test]
fn a_change_of_an_attached_waf_policy_switches_the_ltm_policy_to_a_copy() -> Result<(), Error> {
    let device = Device::default();
    device.add_waf_policy_at(
        "wpid",
        WAF,
        &json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]}),
    );
    device.add_ltm_policy("/P/lp", &[("r1", "0", WAF)]);
    let adaptor = open(&device)?;
    let call = Call::new();
    let policy = ObjectRef::new("asm/policy", WAF);
    let mut tx = adaptor.device("east-a")?.transaction(Some("waf-copy-1"));
    tx.set(
        &policy,
        &["enforcement-mode"],
        Value::Text("transparent".into()),
    );
    // The load finds the LTM policy that enables the WAF policy.
    let outcome = tx.commit(&call)?;
    assert!(outcome.is_committed());
    let copy = device.ltm_policy_waf("/P/lp", "r1", "0").unwrap();
    assert_eq!(bigip_adaptor::copy::logical_name(&copy), WAF);
    assert_ne!(copy, WAF);
    let state = device.state();
    assert_eq!(
        state.waf.by_id["wpid"].fields["enforcementMode"],
        "blocking"
    );
    let id = state.waf.id_of(&copy).unwrap();
    assert_eq!(
        state.waf.by_id[&id].fields["enforcementMode"],
        "transparent"
    );
    // The device marks a new policy modified after its first apply; the
    // stage applies the copy again, so it holds no stored change.
    assert!(!state.waf.by_id[&id].modified, "the copy is settled");
    drop(state);
    // The same change of the original: the copy already has it.
    for (mode, blocked) in [("transparent", false), ("blocking", true)] {
        let mut tx = adaptor
            .device("east-a")?
            .transaction(Some("waf-copy-again"));
        tx.set(&policy, &["enforcement-mode"], Value::Text(mode.into()));
        tx.load(&call)?;
        let preview = tx.preview();
        let codes: Vec<_> = preview.blockers.iter().map(|b| &*b.code).collect();
        let expected: &[&str] = if blocked {
            &["bigip.copy.superseded"]
        } else {
            &[]
        };
        assert_eq!(codes, expected);
        assert_eq!(preview.units.len(), 0, "{:?}", preview.units);
    }
    // The next change goes from the copy to a copy of its own.
    let mut tx = adaptor.device("east-a")?.transaction(Some("waf-copy-2"));
    tx.set(
        &ObjectRef::new("asm/policy", &copy),
        &["enforcement-mode"],
        Value::Text("blocking".into()),
    );
    assert!(tx.commit(&call)?.is_committed());
    let next = device.ltm_policy_waf("/P/lp", "r1", "0").unwrap();
    assert_eq!(bigip_adaptor::copy::logical_name(&next), WAF);
    assert!(next != copy && next != WAF);
    Ok(())
}

/// With the option, each change names the original and goes to the copy in effect.
#[test]
fn a_change_can_follow_the_copy_of_a_waf_policy() -> Result<(), Error> {
    let device = Device::default();
    device.add_waf_policy_at(
        "wpid",
        WAF,
        &json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]}),
    );
    device.add_ltm_policy("/P/lp", &[("r1", "0", WAF)]);
    let adaptor = open(&device)?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    let policy = ObjectRef::new("asm/policy", WAF);
    let change = |id: &str, mode: &str, follow: bool| -> Result<blocking::Transaction, Error> {
        let mut tx = east.transaction(Some(id));
        if follow {
            tx.follow_copies();
        }
        tx.set(&policy, &["enforcement-mode"], Value::Text(mode.into()));
        tx.load(&call)?;
        Ok(tx)
    };
    let used = || device.ltm_policy_waf("/P/lp", "r1", "0").unwrap();
    assert_eq!(east.present_copy(&call, &policy)?, None);
    // Without a copy, the option changes nothing.
    let mut tx = change("follow-1", "transparent", true)?;
    assert!(
        tx.preview()
            .warnings
            .iter()
            .all(|w| w.code != "bigip.copy.followed")
    );
    assert!(tx.commit(&call)?.is_committed());
    let first = used();
    let now = east.present_copy(&call, &policy)?.unwrap();
    assert_eq!(now.key.name.as_deref(), Some(&*first));

    let mut tx = change("follow-2", "blocking", true)?;
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    let followed = preview
        .warnings
        .iter()
        .find(|w| w.code == "bigip.copy.followed");
    let followed = &followed.unwrap().message;
    assert!(
        followed.contains(WAF) && followed.contains(&first),
        "{followed}"
    );
    // The same edits again name the copy only one time.
    tx.load(&call)?;
    assert_eq!(tx.edits().count(), 2);
    let outcome = tx.commit(&call)?;
    assert!(outcome.is_committed());
    let second = used();
    assert!(second != first && second != WAF);
    let after = east.present_copy(&call, &policy)?.unwrap();
    assert_eq!(after.key.name.as_deref(), Some(&*second));
    assert_ne!(after.version, now.version);

    // A second change with the same state does nothing, and a revert gives the
    // traffic back to the first copy.
    let same = change("follow-3", "blocking", true)?.preview();
    assert!(
        same.is_ready() && same.units.is_empty(),
        "{:?}",
        same.blockers
    );
    assert!(outcome.revert(&call)?.is_committed());
    assert_eq!(used(), first);

    // Another writer changes the record after the preview.
    let group = bigip_adaptor::copy::generation_group(&policy);
    let mut tx = change("follow-4", "blocking", true)?;
    assert!(tx.preview().is_ready());
    let record = |name: &str| {
        let mut state = device.state();
        let group = state.data_groups.get_mut(&format!("/P/{group}")).unwrap();
        group.0.insert("current".into(), name.into());
    };
    record("/P/other");
    let commits = device.state().commits;
    let refused = tx.commit(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.preview.changed");
    assert_eq!(device.state().commits, commits);
    let refused = change("follow-5", "blocking", true)?.preview().blockers;
    assert_eq!(refused[0].code, "bigip.copy.superseded");
    assert!(east.present_copy(&call, &policy).is_err());
    record(&first);
    let blocked = change("follow-6", "blocking", false)?.preview().blockers;
    assert_eq!(blocked[0].code, "bigip.copy.superseded");
    assert!(blocked[0].message.contains(&first));
    Ok(())
}

#[test]
fn a_change_of_an_attached_access_profile_switches_the_virtual_server_to_a_copy()
-> Result<(), Error> {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(
        PROFILE,
        "/P/portal_ap",
        &[(ENTRY, "Start"), ("/P/portal_end", "Allow")],
    );
    device.add_virtual("/P/vs", &["/Common/http", PROFILE]);
    let adaptor = open(&device)?;
    let call = Call::new();
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    let mut tx = adaptor.device("east-a")?.transaction(Some("access-copy-1"));
    tx.set(&item, &["caption"], Value::Text("Begin".into()));
    tx.activation(
        &ObjectRef::new("apm/profile/access", PROFILE),
        bigip_control::Activation::Copy,
    );
    // The load finds the virtual server that uses the profile.
    tx.load(&call)?;
    let effects: Vec<_> = tx.preview().units.into_iter().map(|u| u.native).collect();
    let ends = |native: &&String| native.contains("effect: The switch ends each open session");
    assert_eq!(effects.iter().filter(ends).count(), 1, "{effects:#?}");
    let outcome = tx.commit(&call)?;
    assert!(outcome.is_committed());
    let profiles = device.virtual_profiles("/P/vs");
    let copy = profiles
        .iter()
        .find(|p| p.starts_with("/P/portal_g"))
        .cloned()
        .unwrap();
    assert_eq!(profiles.len(), 2);
    assert_eq!(bigip_adaptor::copy::logical_name(&copy), PROFILE);
    let state = device.state();
    // The source holds the old caption and was not applied again.
    assert_eq!(state.access_objects.items[ENTRY], "Start");
    assert_eq!(state.access[PROFILE], 4);
    // The copy holds the change, and it was applied before the switch.
    let suffix = copy.trim_start_matches(PROFILE);
    assert_eq!(
        state.access_objects.items[&format!("{ENTRY}{suffix}")],
        "Begin"
    );
    assert_eq!(state.access[&copy], 1);
    assert!(state.access_objects.unapplied.is_empty());
    let group = format!(
        "/P/{}",
        bigip_adaptor::copy::generation_group(&ObjectRef::new("apm/profile/access", PROFILE))
    );
    let records = state.data_groups[&group].0.clone();
    assert_eq!(records["current"], copy);
    assert_eq!(records["previous"], PROFILE);
    drop(state);
    // The same change again names the original, and the copy already has it.
    for mode in [None, Some(bigip_control::Activation::Copy)] {
        let mut tx = adaptor.device("east-a")?.transaction(Some("access-copy-2"));
        tx.set(&item, &["caption"], Value::Text("Begin".into()));
        if let Some(mode) = mode {
            tx.activation(&ObjectRef::new("apm/profile/access", PROFILE), mode);
        }
        tx.load(&call)?;
        let preview = tx.preview();
        assert!(preview.is_ready(), "{:?}", preview.blockers);
        assert_eq!(preview.units.len(), 0, "{:?}", preview.units);
        // Another change of the original would not reach the users.
        tx.set(&item, &["caption"], Value::Text("Next".into()));
        tx.load(&call)?;
        let blockers = tx.preview().blockers;
        assert_eq!(blockers.len(), 1);
        assert_eq!(blockers[0].code, "bigip.copy.superseded");
        assert!(blockers[0].message.contains(&copy));
    }
    // With the option, the same edit goes to the item of the copy.
    let mut tx = adaptor.device("east-a")?.transaction(Some("access-copy-4"));
    tx.follow_copies();
    tx.set(&item, &["caption"], Value::Text("Next".into()));
    tx.load(&call)?;
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    let keys: Vec<_> = tx.edits().map(|edit| edit.key().clone()).collect();
    assert_eq!(keys[0].name.as_deref(), Some(&*format!("{ENTRY}{suffix}")));
    assert_eq!(keys[1], ObjectRef::new("apm/profile/access", PROFILE));
    // The next change names the copy.
    let mut tx = adaptor.device("east-a")?.transaction(Some("access-copy-3"));
    let item = ObjectRef::new("apm/policy/policy-item", &format!("{ENTRY}{suffix}"));
    tx.set(&item, &["caption"], Value::Text("Next".into()));
    tx.load(&call)?;
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    assert_ne!(preview.units.len(), 0);
    Ok(())
}

#[test]
fn a_copy_of_an_access_profile_with_its_own_customization_stops_before_the_switch()
-> Result<(), Error> {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(PROFILE, "/P/portal_ap", &[(ENTRY, "Start")]);
    device.add_virtual("/P/vs", &["/Common/http", PROFILE]);
    device.customize_access_profile(PROFILE);
    let adaptor = open(&device)?;
    let call = Call::new();
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    let mut tx = adaptor.device("east-a")?.transaction(Some("access-copy-2"));
    tx.set(&item, &["caption"], Value::Text("Begin".into()));
    tx.activation(
        &ObjectRef::new("apm/profile/access", PROFILE),
        bigip_control::Activation::Copy,
    );
    let error = tx.commit(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.copy.customized");
    assert_eq!(device.virtual_profiles("/P/vs"), ["/Common/http", PROFILE]);
    assert_eq!(device.state().access_objects.items[ENTRY], "Start");
    Ok(())
}

#[test]
fn a_refused_switch_removes_the_copy_and_the_draft_that_the_prepare_staged() -> Result<(), Error> {
    let device = Device::default();
    device.add_waf_policy_at(
        "wpid",
        WAF,
        &json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]}),
    );
    device.add_ltm_policy("/P/lp", &[("r1", "0", WAF)]);
    let adaptor = open(&device)?;
    let call = Call::new();
    let policy = ObjectRef::new("asm/policy", WAF);
    let mut tx = adaptor
        .device("east-a")?
        .transaction(Some("waf-copy-abort"));
    tx.set(
        &policy,
        &["enforcement-mode"],
        Value::Text("transparent".into()),
    );
    // The publish is in the switch: the device refuses each request of it.
    for _ in 0..8 {
        device.fault("POST", "/mgmt/tm/ltm/policy", false);
    }
    let error = tx.commit(&call).unwrap_err();
    device.clear_faults();
    assert_ne!(error.problem().code, "bigip.run.in-doubt", "{error:?}");
    let state = device.state();
    let paths: Vec<&str> = state.waf.by_id.values().map(|p| &*p.full_path).collect();
    assert_eq!(
        paths,
        [WAF],
        "the copy is gone: {error:?} {:#?}",
        &state.log[state.log.len().saturating_sub(25)..]
    );
    assert!(
        !state.ltm_policies.contains_key("/P/Drafts/lp"),
        "the draft is gone"
    );
    drop(state);
    assert_eq!(
        device.ltm_policy_waf("/P/lp", "r1", "0").as_deref(),
        Some(WAF)
    );
    Ok(())
}

#[test]
fn a_refused_switch_removes_the_staged_access_copy() -> Result<(), Error> {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(PROFILE, "/P/portal_ap", &[(ENTRY, "Start")]);
    device.add_virtual("/P/vs", &["/Common/http", PROFILE]);
    let before = device.state().access_objects.clone();
    let adaptor = open(&device)?;
    let call = Call::new();
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    let mut tx = adaptor
        .device("east-a")?
        .transaction(Some("access-copy-abort"));
    tx.set(&item, &["caption"], Value::Text("Begin".into()));
    tx.activation(
        &ObjectRef::new("apm/profile/access", PROFILE),
        bigip_control::Activation::Copy,
    );
    // The device refuses each request of the switch.
    for _ in 0..8 {
        device.fault("POST", "/mgmt/tm/ltm/virtual/~P~vs/profiles", false);
    }
    tx.commit(&call).unwrap_err();
    device.clear_faults();
    assert_eq!(device.virtual_profiles("/P/vs"), ["/Common/http", PROFILE]);
    let state = device.state();
    assert_eq!(state.access_objects, before, "the copy is gone");
    assert_eq!(state.access.keys().collect::<Vec<_>>(), [PROFILE]);
    Ok(())
}

#[test]
fn an_attached_waf_policy_set_in_place_changes_without_a_copy() -> Result<(), Error> {
    let device = Device::default();
    device.add_waf_policy_at(
        "wpid",
        WAF,
        &json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]}),
    );
    device.add_ltm_policy("/P/lp", &[("r1", "0", WAF)]);
    let adaptor = open(&device)?;
    let call = Call::new();
    let policy = ObjectRef::new("asm/policy", WAF);
    let mut tx = adaptor
        .device("east-a")?
        .transaction(Some("waf-in-place-1"));
    tx.set(
        &policy,
        &["enforcement-mode"],
        Value::Text("transparent".into()),
    );
    tx.activation(&policy, bigip_control::Activation::InPlace);
    tx.load(&call)?;
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    assert_eq!(
        preview
            .in_place
            .iter()
            .map(|p| p.target.as_deref())
            .collect::<Vec<_>>(),
        [Some(policy.to_string().as_str())]
    );
    assert!(
        preview
            .units
            .iter()
            .any(|u| u.native.contains("effect: in place, before the switch")),
        "{:?}",
        preview.units
    );
    assert!(tx.commit(&call)?.is_committed());
    // No copy: the LTM policy still enables the policy, which holds the
    // change and was applied.
    assert_eq!(
        device.ltm_policy_waf("/P/lp", "r1", "0").as_deref(),
        Some(WAF)
    );
    let state = device.state();
    assert_eq!(state.waf.by_id.len(), 1);
    assert_eq!(
        state.waf.by_id["wpid"].fields["enforcementMode"],
        "transparent"
    );
    assert!(!state.waf.by_id["wpid"].modified, "the policy was applied");
    Ok(())
}

#[test]
fn an_attached_access_profile_changes_in_place_by_default() -> Result<(), Error> {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(
        PROFILE,
        "/P/portal_ap",
        &[(ENTRY, "Start"), ("/P/portal_end", "Allow")],
    );
    device.add_virtual("/P/vs", &["/Common/http", PROFILE]);
    let adaptor = open(&device)?;
    let call = Call::new();
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    let profile = ObjectRef::new("apm/profile/access", PROFILE);
    let mut tx = adaptor
        .device("east-a")?
        .transaction(Some("access-in-place-1"));
    tx.set(&item, &["caption"], Value::Text("Begin".into()));
    tx.load(&call)?;
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    assert_eq!(preview.in_place.len(), 1);
    assert_eq!(
        preview.in_place[0].target.as_deref(),
        Some(profile.to_string().as_str())
    );
    let ends = "ends each open session";
    assert!(preview.units.iter().all(|unit| !unit.native.contains(ends)));
    assert!(tx.commit(&call)?.is_committed());
    assert_eq!(device.virtual_profiles("/P/vs"), ["/Common/http", PROFILE]);
    let state = device.state();
    assert_eq!(state.access_objects.items[ENTRY], "Begin");
    assert_eq!(state.access[PROFILE], 5, "one apply of the profile");
    assert!(state.access_objects.unapplied.is_empty());
    Ok(())
}

#[test]
fn an_activation_for_a_kind_without_a_choice_is_a_blocker() -> Result<(), Error> {
    let device = Device::default();
    device.add_virtual("/P/vs", &["/Common/http"]);
    let adaptor = open(&device)?;
    let mut tx = adaptor.device("east-a")?.transaction(Some("in-place-kind"));
    tx.activation(
        &ObjectRef::new("ltm/virtual", "/P/vs"),
        bigip_control::Activation::InPlace,
    );
    tx.load(&Call::new())?;
    let codes: Vec<String> = tx.preview().blockers.into_iter().map(|p| p.code).collect();
    assert_eq!(codes, ["bigip.activation.kind"]);
    Ok(())
}

/// The profile of the virtual server, and the generation that the device
/// records as current.
#[test]
fn a_copy_of_an_access_profile_in_a_folder_is_a_blocker() -> Result<(), Error> {
    const PORTAL: &str = "/Tenant/App/portal";
    let device = Device::default();
    device.add_access_profile(PORTAL, 4);
    device.add_access_policy(
        PORTAL,
        "/Tenant/App/portal_ap",
        &[("/Tenant/App/portal_ent", "Start")],
    );
    device.add_virtual("/P/vs", &[PORTAL]);
    let adaptor = open(&device)?;
    let mut tx = adaptor.device("east-a")?.transaction(None);
    let item = ObjectRef::new("apm/policy/policy-item", &format!("{PORTAL}_ent"));
    tx.set(&item, &["caption"], Value::Text("Begin".into()));
    tx.activation(
        &ObjectRef::new("apm/profile/access", PORTAL),
        bigip_control::Activation::Copy,
    );
    tx.load(&Call::new())?;
    let codes: Vec<_> = tx
        .preview()
        .blockers
        .iter()
        .map(|one| one.code.clone())
        .collect();
    assert_eq!(codes, ["bigip.activation.kind"]);
    Ok(())
}

fn access_in_effect(device: &Device) -> (String, String) {
    let profile = device.virtual_profiles("/P/vs").pop().unwrap();
    let key = ObjectRef::new("apm/profile/access", PROFILE);
    let group = format!("/P/{}", bigip_adaptor::copy::generation_group(&key));
    let current = device.state().data_groups[&group].0["current"].clone();
    (profile, current)
}

fn begin(
    adaptor: &blocking::Adaptor,
    run: &str,
    suffix: &str,
    caption: &str,
) -> Result<blocking::CommitOutcome, Error> {
    let mut tx = adaptor.device("east-a")?.transaction(Some(run));
    let item = ObjectRef::new("apm/policy/policy-item", &format!("{ENTRY}{suffix}"));
    tx.set(&item, &["caption"], Value::Text(caption.into()));
    let profile = ObjectRef::new("apm/profile/access", &format!("{PROFILE}{suffix}"));
    tx.activation(&profile, bigip_control::Activation::Copy);
    tx.commit(&Call::new())
}

#[test]
fn the_revert_of_a_switch_to_an_access_copy_switches_back() -> Result<(), Error> {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(PROFILE, "/P/portal_ap", &[(ENTRY, "Start")]);
    device.add_virtual("/P/vs", &["/Common/http", PROFILE]);
    let adaptor = open(&device)?;
    let call = Call::new();
    let first = begin(&adaptor, "copy-1", "", "Begin")?;
    let (copy, _) = access_in_effect(&device);
    let suffix = copy.trim_start_matches(PROFILE).to_owned();
    let of_copy = format!("{ENTRY}{suffix}");

    let back = first.revert(&call)?;
    assert!(back.is_committed());
    let original = (PROFILE.to_owned(), PROFILE.to_owned());
    assert_eq!(access_in_effect(&device), original);
    // Neither generation changes, and the original has no new apply.
    let state = device.state();
    assert_eq!(state.access_objects.items[ENTRY], "Start");
    assert_eq!(state.access_objects.items[&of_copy], "Begin");
    assert_eq!(state.access[PROFILE], 4);
    drop(state);

    // The revert of the revert gives the copy its traffic again.
    let again = back.revert(&call)?;
    assert_eq!(access_in_effect(&device), (copy.clone(), copy.clone()));
    again.revert(&call)?;
    assert_eq!(access_in_effect(&device), original);

    // The original names work again, and the same change uses the same copy.
    begin(&adaptor, "copy-2", "", "Begin")?;
    assert_eq!(access_in_effect(&device), (copy.clone(), copy));

    // After a later switch, the first change has no traffic to give back.
    let later = begin(&adaptor, "copy-3", &suffix, "Next")?;
    let (newest, _) = access_in_effect(&device);
    let refused = first.revert(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.revert.copy");
    assert_eq!(access_in_effect(&device).0, newest);
    assert!(later.revert(&call)?.is_committed());
    assert_eq!(access_in_effect(&device).0, format!("{PROFILE}{suffix}"));
    Ok(())
}

#[test]
fn the_revert_of_a_switch_to_a_waf_copy_switches_back() -> Result<(), Error> {
    let device = Device::default();
    device.add_waf_policy_at(
        "wpid",
        WAF,
        &json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]}),
    );
    device.add_ltm_policy("/P/lp", &[("r1", "0", WAF)]);
    let adaptor = open(&device)?;
    let call = Call::new();
    let change = |run: &str| {
        let mut tx = adaptor.device("east-a")?.transaction(Some(run));
        let policy = ObjectRef::new("asm/policy", WAF);
        tx.set(
            &policy,
            &["enforcement-mode"],
            Value::Text("transparent".into()),
        );
        tx.commit(&call)
    };
    let used = || device.ltm_policy_waf("/P/lp", "r1", "0").unwrap();
    let outcome = change("waf-1")?;
    let copy = used();
    assert_ne!(copy, WAF);
    assert!(outcome.revert(&call)?.is_committed());
    assert_eq!(used(), WAF);
    let state = device.state();
    let mode = |name: &str| {
        let id = state.waf.id_of(name).unwrap();
        state.waf.by_id[&id].fields["enforcementMode"].clone()
    };
    assert_eq!(
        (mode(WAF), mode(&copy)),
        (json!("blocking"), json!("transparent"))
    );
    drop(state);
    change("waf-2")?;
    assert_eq!(used(), copy);
    Ok(())
}

/// A device with a WAF policy and an access profile that traffic uses.
fn both_policies() -> Device {
    let device = Device::default();
    device.add_waf_policy_at(
        "wpid",
        WAF,
        &json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]}),
    );
    device.add_ltm_policy("/P/lp", &[("r1", "0", WAF)]);
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(PROFILE, "/P/portal_ap", &[(ENTRY, "Start")]);
    device.add_virtual("/P/vs", &["/Common/http", PROFILE]);
    device
}

/// A stage that changes both policies of each device, prepared.
fn prepare_both<const N: usize>(
    names: [&str; N],
    policy: blocking::ReleasePolicy,
) -> Result<([Device; N], blocking::PreparedEstate), Error> {
    prepare_with(names, policy, &|_| {})
}

/// As [`prepare_both`], with one more edit.
fn prepare_with<const N: usize>(
    names: [&str; N],
    policy: blocking::ReleasePolicy,
    edit: &dyn Fn(&mut blocking::Transaction),
) -> Result<([Device; N], blocking::PreparedEstate), Error> {
    let devices = names.map(|_| both_policies());
    let drivers = names.iter().zip(&devices).map(|(name, device)| {
        let connection = Connection::exchange(device.clone());
        (*name, RestDriver::new(connection))
    });
    let adaptor = blocking::Adaptor::open(drivers, Providers::in_memory())?;
    let estate = blocking::Estate::new(adaptor, vec![]);
    let stage = blocking::Stage {
        name: "both".into(),
        devices: names.map(Into::into).to_vec(),
    };
    let mut tx = estate.transaction("policies", &stage);
    tx.policy(policy);
    tx.edit_each(|_, tx| {
        tx.set(
            &ObjectRef::new("asm/policy", WAF),
            &["enforcement-mode"],
            Value::Text("transparent".into()),
        );
        tx.set(
            &ObjectRef::new("apm/policy/policy-item", ENTRY),
            &["caption"],
            Value::Text("Begin".into()),
        );
        edit(tx);
    })?;
    let prepared = tx.prepare(&Call::new())?;
    Ok((devices, prepared))
}

fn refuse_switch(device: &Device) {
    for _ in 0..8 {
        device.fault("POST", "/mgmt/tm/ltm/policy", false);
    }
}

fn caption_of(device: &Device) -> String {
    device.state().access_objects.items[ENTRY].clone()
}

#[test]
fn a_stage_of_two_devices_changes_both_policies_or_switches_the_first_one_back() -> Result<(), Error>
{
    for refuse in [false, true] {
        let names = ["east-a", "west-a"];
        let (devices, prepared) = prepare_both(names, blocking::ReleasePolicy::Revert)?;
        let call = Call::new();
        if refuse {
            refuse_switch(&devices[1]);
        }
        let result = prepared.commit(&call);
        assert_eq!(result.is_err(), refuse, "{:?}", result.as_ref().err());
        if let Err(error) = &result {
            assert_eq!(
                error.problem().message,
                "west-a refused after the decision; policy revert; no device keeps the change"
            );
        }
        for (name, device) in names.iter().zip(&devices) {
            let used = device.ltm_policy_waf("/P/lp", "r1", "0").unwrap();
            let caption = caption_of(device);
            // The access profile changes in place, before the switch, so the
            // device that refuses its switch gets the old value again.
            let expected = if refuse { "Start" } else { "Begin" };
            assert_eq!((used == WAF, &*caption), (refuse, expected), "{name}");
        }
    }
    Ok(())
}

#[test]
fn a_stage_that_holds_names_each_device_that_keeps_a_change() -> Result<(), Error> {
    let names = ["a", "b", "c"];
    let (devices, prepared) = prepare_both(names, blocking::ReleasePolicy::Hold)?;
    refuse_switch(&devices[1]);
    let error = prepared.commit(&Call::new()).unwrap_err();
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    assert_eq!(
        error.problem().message,
        format!(
            "b refused after the decision; policy hold; not switched back: a; b keeps the changes from before its switch: {item}; c keeps the changes from before its switch: {item}"
        )
    );
    for device in &devices {
        assert_eq!(caption_of(device), "Begin");
    }
    Ok(())
}

/// The stage undoes the changes in place of both policies before its switch, also
/// when a synchronisation of WAF policies started after the prepare.
#[test]
fn a_stopped_stage_undoes_a_waf_change_in_place_without_a_copy() -> Result<(), Error> {
    let policy = ObjectRef::new("asm/policy", WAF);
    let edit = |tx: &mut blocking::Transaction| {
        tx.activation(&policy, bigip_control::Activation::InPlace);
        let server = ObjectRef::new("ltm/virtual", "/P/vs");
        tx.set(&server, &["description"], Value::Text("new".into()));
    };
    let ([device], prepared) = prepare_with(["a"], blocking::ReleasePolicy::Revert, &edit)?;
    let mode = || {
        let state = device.state();
        assert_eq!(state.waf.by_id.len(), 1);
        state.waf.by_id["wpid"].fields["enforcementMode"].clone()
    };
    assert_eq!(mode(), "transparent");
    device.state().asm_sync = Some("enabled");
    let stopped = prepared.stop()?;
    assert_eq!(stopped.state, blocking::EstateState::Aborted);
    assert_eq!(stopped.first_failure, None);
    assert_eq!(mode(), "blocking");
    assert_eq!(caption_of(&device), "Start");
    Ok(())
}

/// How a test connects: REST alone, or tmsh with the WAF service over REST.
fn each_carrier() -> Result<Vec<(Device, blocking::Adaptor)>, Error> {
    [false, true]
        .into_iter()
        .map(|tmsh| {
            let device = Device::default();
            device.add_waf_policy_at(
                "wpid",
                WAF,
                &json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]}),
            );
            device.add_ltm_policy("/P/lp", &[("r1", "0", WAF), ("r2", "0", WAF)]);
            let adaptor = if tmsh {
                let driver = Driver::from(TmshDriver::new(Connection::tmsh(device.clone())));
                blocking::Adaptor::open(
                    [(
                        "east-a",
                        driver.with_asm(Connection::exchange(device.clone())),
                    )],
                    Providers::in_memory(),
                )?
            } else {
                open(&device)?
            };
            Ok((device, adaptor))
        })
        .collect()
}

type Edit<'a> = &'a dyn Fn(&mut blocking::Transaction);

#[test]
fn a_rule_and_the_waf_policy_of_an_ltm_policy_go_into_one_draft() -> Result<(), Error> {
    let call = Call::new();
    let lp = ObjectRef::new("ltm/policy", "/P/lp");
    let rule = |name: &str| lp.clone().part("ltm/policy/rules", name);
    let to_waf = format!("asm enable policy {WAF}");
    let header = "http-header insert name X-A value a";
    let both = format!("{header}\n{to_waf}");
    let conditions: Edit = &|tx| {
        let host = "http-host host values { a.example.com }";
        tx.set(&rule("r1"), &["conditions"], host.into());
    };
    let actions: Edit = &|tx| tx.set(&rule("r1"), &["actions"], both.as_str().into());
    let deleted: Edit = &|tx| tx.delete(&rule("r2"));
    let added: Edit = &|tx| {
        let actions = ("actions".to_owned(), to_waf.as_str().into());
        tx.add(
            &rule("r3"),
            [("ordinal".to_owned(), Value::Integer(5)), actions],
        );
    };
    for (edit, users) in [
        (conditions, &[("r1", "0"), ("r2", "0")][..]),
        (actions, &[("r1", "1"), ("r2", "0")]),
        (deleted, &[("r1", "0")]),
        (added, &[("r1", "0"), ("r2", "0"), ("r3", "0")]),
    ] {
        for (device, adaptor) in each_carrier()? {
            let before = device.state().ltm_policies["/P/lp"]["rulesReference"].clone();
            let mut tx = adaptor.device("east-a")?.transaction(None);
            tx.set(
                &ObjectRef::new("asm/policy", WAF),
                &["enforcement-mode"],
                Value::Text("transparent".into()),
            );
            edit(&mut tx);
            let mut outcome = tx.commit(&call)?;
            assert!(outcome.is_committed());
            let copy = device.ltm_policy_waf("/P/lp", "r1", users[0].1).unwrap();
            assert_ne!(copy, WAF);
            for (rule, action) in users {
                let named = device.ltm_policy_waf("/P/lp", rule, action);
                assert_eq!(named.as_ref(), Some(&copy), "{rule}");
            }
            assert!(!device.state().ltm_policies.contains_key("/P/Drafts/lp"));

            outcome.accept_irreversible();
            assert!(outcome.revert(&call)?.is_committed());
            assert_eq!(
                device.ltm_policy_waf("/P/lp", "r1", "0").as_deref(),
                Some(WAF)
            );
            assert_eq!(
                device.ltm_policy_waf("/P/lp", "r2", "0").as_deref(),
                Some(WAF)
            );
            let state = device.state();
            let after = &state.ltm_policies["/P/lp"]["rulesReference"]["items"];
            assert_eq!(
                after.as_array().unwrap().len(),
                before["items"].as_array().unwrap().len()
            );
            assert!(!state.ltm_policies.contains_key("/P/Drafts/lp"));
        }
    }
    Ok(())
}

/// A rule, the WAF policy and the access policy of each device, in one stage.
#[test]
fn a_stage_changes_a_rule_and_both_policies_and_goes_back() -> Result<(), Error> {
    use blocking::ReleasePolicy::{Retry, Revert};
    let rule = ObjectRef::new("ltm/policy", "/P/lp").part("ltm/policy/rules", "r1");
    let actions = format!("http-header insert name X-A value a\nasm enable policy {WAF}");
    for (policy, refused, back) in [(Revert, 0, false), (Revert, 8, true), (Retry, 1, false)] {
        let names = ["east-a", "west-a"];
        let (devices, prepared) = prepare_with(names, policy, &|tx| {
            tx.set(&rule, &["actions"], actions.as_str().into());
        })?;
        for _ in 0..refused {
            devices[1].fault("POST", "/mgmt/tm/ltm/policy", false);
        }
        let result = prepared.commit(&Call::new());
        assert_eq!(result.is_err(), back, "{:?}", result.as_ref().err());
        for device in &devices {
            let used = |action| device.ltm_policy_waf("/P/lp", "r1", action);
            if back {
                assert_eq!((used("0").as_deref(), used("1")), (Some(WAF), None));
            } else {
                assert_eq!(used("0"), None);
                assert_ne!(used("1").unwrap(), WAF);
            }
            assert_eq!(caption_of(device), if back { "Start" } else { "Begin" });
            assert!(!device.state().ltm_policies.contains_key("/P/Drafts/lp"));
        }
    }
    Ok(())
}

#[test]
fn two_waf_policies_of_one_ltm_policy_go_into_one_draft() -> Result<(), Error> {
    const OTHER: &str = "/P/wq";
    let device = Device::default();
    for (id, name) in [("wpid", WAF), ("wqid", OTHER)] {
        let fields = json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]});
        device.add_waf_policy_at(id, name, &fields);
    }
    device.add_ltm_policy("/P/lp", &[("r1", "0", WAF), ("r2", "0", OTHER)]);
    let mut tx = open(&device)?.device("east-a")?.transaction(None);
    for name in [WAF, OTHER] {
        let mode = Value::Text("transparent".into());
        tx.set(
            &ObjectRef::new("asm/policy", name),
            &["enforcement-mode"],
            mode,
        );
    }
    let outcome = tx.commit(&Call::new())?;
    let used = || ["r1", "r2"].map(|rule| device.ltm_policy_waf("/P/lp", rule, "0").unwrap());
    let [one, other] = used();
    assert!(one != WAF && other != OTHER, "{one} {other}");
    assert!(outcome.revert(&Call::new())?.is_committed());
    assert_eq!(used(), [WAF, OTHER]);
    Ok(())
}

#[test]
fn a_transaction_that_names_the_original_again_keeps_the_copy() -> Result<(), Error> {
    let call = Call::new();
    let rule = ObjectRef::new("ltm/policy", "/P/lp").part("ltm/policy/rules", "r1");
    let actions = |name: &str, value: &str| {
        format!("http-header insert name X-A value {value}\nasm enable policy {name}")
    };
    for (device, adaptor) in each_carrier()? {
        let used = || device.ltm_policy_waf("/P/lp", "r1", "1").unwrap();
        let start = |name: &str, value: &str, with_waf: bool| {
            let mut tx = adaptor.device("east-a")?.transaction(None);
            if with_waf {
                tx.set(
                    &ObjectRef::new("asm/policy", WAF),
                    &["enforcement-mode"],
                    Value::Text("transparent".into()),
                );
            }
            tx.set(&rule, &["actions"], actions(name, value).as_str().into());
            tx.push(bigip_control::Edit::RequireLink {
                key: rule.clone(),
                field: "policy".into(),
                name: WAF.into(),
            });
            Ok::<_, Error>(tx)
        };
        assert!(start(WAF, "a", true)?.commit(&call)?.is_committed());
        let copy = used();
        assert_ne!(copy, WAF);

        // The same transaction again, and the rule alone, write nothing.
        for with_waf in [true, false] {
            let commits = device.state().commits;
            let preview = start(WAF, "a", with_waf)?.qualify(&call)?;
            assert_eq!(preview.blockers, []);
            let warnings: Vec<_> = preview.warnings.iter().map(|one| &*one.code).collect();
            assert_eq!(warnings, ["bigip.copy.kept"]);
            assert!(preview.warnings[0].message.contains(&copy));
            assert_eq!(preview.units, []);
            start(WAF, "a", with_waf)?.commit(&call)?;
            assert_eq!((used(), device.state().commits), (copy.clone(), commits));
        }

        // Another change of the rule keeps the copy, and so does its revert.
        let changed = start(WAF, "b", false)?.commit(&call)?;
        assert_eq!(used(), copy);
        assert!(changed.revert(&call)?.is_committed());
        assert_eq!(used(), copy);
    }
    Ok(())
}

#[test]
fn a_revert_gives_a_rule_the_original_again() -> Result<(), Error> {
    const COPY: &str = "/P/wp_g0123456789ab";
    let call = Call::new();
    let device = Device::default();
    for (id, name) in [("wpid", WAF), ("wcid", COPY)] {
        device.add_waf_policy_at(id, name, &json!({"enforcementMode": "blocking"}));
    }
    device.add_ltm_policy("/P/lp", &[("r1", "0", WAF)]);
    let rule = ObjectRef::new("ltm/policy", "/P/lp").part("ltm/policy/rules", "r1");
    let mut tx = open(&device)?.device("east-a")?.transaction(None);
    let actions = format!("asm enable policy {COPY}");
    tx.set(&rule, &["actions"], actions.as_str().into());
    let outcome = tx.commit(&call)?;
    let used = || device.ltm_policy_waf("/P/lp", "r1", "0");
    assert_eq!(used().as_deref(), Some(COPY));
    assert!(outcome.revert(&call)?.is_committed());
    assert_eq!(used().as_deref(), Some(WAF));
    Ok(())
}

#[test]
fn a_transaction_that_names_the_original_profile_again_keeps_the_copy() -> Result<(), Error> {
    let call = Call::new();
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(PROFILE, "/P/portal_ap", &[(ENTRY, "Start")]);
    device.add_virtual("/P/vs", &["/Common/http", PROFILE]);
    let rest = open(&device)?;
    let tmsh = blocking::Adaptor::open(
        [("east-a", TmshDriver::new(Connection::tmsh(device.clone())))],
        Providers::in_memory(),
    )?;
    let server = ObjectRef::new("ltm/virtual", "/P/vs");
    let attached = server.clone().part("ltm/virtual/profiles", PROFILE);
    let ensure = || bigip_control::Edit::Ensure {
        key: attached.clone(),
        fields: [].into(),
    };
    let start = |adaptor: &blocking::Adaptor, with_item: bool| {
        let mut tx = adaptor.device("east-a")?.transaction(None);
        if with_item {
            let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
            tx.set(&item, &["caption"], Value::Text("Begin".into()));
            let profile = ObjectRef::new("apm/profile/access", PROFILE);
            tx.activation(&profile, bigip_control::Activation::Copy);
        }
        tx.push(ensure());
        tx.push(bigip_control::Edit::RequireLink {
            key: server.clone(),
            field: "profiles".into(),
            name: PROFILE.into(),
        });
        Ok::<_, Error>(tx)
    };
    let first = start(&rest, true)?.commit(&call)?;
    let (copy, _) = access_in_effect(&device);
    assert_ne!(copy, PROFILE);
    let after = device.virtual_profiles("/P/vs");
    for (adaptor, with_item) in [(&rest, true), (&rest, false), (&tmsh, false)] {
        let preview = start(adaptor, with_item)?.qualify(&call)?;
        assert_eq!(preview.blockers, []);
        assert_eq!(preview.units, []);
        let warnings: Vec<_> = preview.warnings.iter().map(|one| &*one.code).collect();
        assert_eq!(warnings, ["bigip.copy.kept"]);
        assert!(preview.warnings[0].message.contains(&copy));
        start(adaptor, with_item)?.commit(&call)?;
        assert_eq!(device.virtual_profiles("/P/vs"), after);
    }
    assert!(first.revert(&call)?.is_committed());
    assert_eq!(access_in_effect(&device).0, PROFILE);
    Ok(())
}

/// A change of the WAF policy that traffic uses.
fn change_waf(adaptor: &blocking::Adaptor) -> Result<blocking::Transaction, Error> {
    let mut tx = adaptor.device("east-a")?.transaction(None);
    tx.set(
        &ObjectRef::new("asm/policy", WAF),
        &["enforcement-mode"],
        Value::Text("transparent".into()),
    );
    Ok(tx)
}

/// The program chose the way of the change, so its revert goes the same way: it
/// makes no copy, and a later synchronisation of WAF policies does not stop it.
#[test]
fn the_revert_of_a_waf_change_in_place_goes_in_place() -> Result<(), Error> {
    let call = Call::new();
    let policy = ObjectRef::new("asm/policy", WAF);
    for later in ["disabled", "enabled", ""] {
        for (device, adaptor) in each_carrier()? {
            let state = || {
                let state = device.state();
                assert_eq!(state.waf.by_id.len(), 1, "{:?}", state.waf.by_id.keys());
                let (_, waf) = state.waf.by_id.iter().next().unwrap();
                assert!(!waf.modified, "the policy was applied");
                waf.fields["enforcementMode"].clone()
            };
            let first = state();
            device.state().asm_sync = Some("disabled");
            let mut tx = change_waf(&adaptor)?;
            tx.activation(&policy, bigip_control::Activation::InPlace);
            let outcome = tx.commit(&call)?;
            assert_eq!(state(), "transparent");

            device.state().asm_sync = Some(later);
            let back = outcome.revert(&call)?;
            assert!(back.is_committed());
            assert_eq!(state(), first);
            assert!(back.revert(&call)?.is_committed());
            assert_eq!(state(), "transparent");
            let used = device.ltm_policy_waf("/P/lp", "r1", "0");
            assert_eq!(used.as_deref(), Some(WAF));
        }
    }
    Ok(())
}

/// BIG-IP can give one unit the old policy of another one again, minutes after a
/// commit that read back right.
#[test]
fn a_waf_change_in_place_is_refused_where_a_device_group_synchronises_waf_policies()
-> Result<(), Error> {
    let call = Call::new();
    let policy = ObjectRef::new("asm/policy", WAF);
    for (setting, code) in [
        ("enabled", "bigip.activation.synchronised"),
        ("", "bigip.activation.sync-unread"),
    ] {
        for (device, adaptor) in each_carrier()? {
            let change = || {
                let mut tx = change_waf(&adaptor)?;
                tx.activation(&policy, bigip_control::Activation::InPlace);
                Ok::<_, Error>(tx)
            };
            device.state().asm_sync = Some(setting);
            let mut tx = change()?;
            tx.load(&call)?;
            let blockers = tx.preview().blockers;
            let codes: Vec<_> = blockers.iter().map(|one| &*one.code).collect();
            assert_eq!(codes, [code]);
            assert!(blockers[0].message.contains("changes in place"));
            assert_eq!(tx.commit(&call).unwrap_err().problem().code, code);

            // The setting changes after the preview.
            device.state().asm_sync = Some("disabled");
            let mut tx = change()?;
            tx.load(&call)?;
            assert!(tx.preview().is_ready());
            device.state().asm_sync = Some(setting);
            assert_eq!(tx.commit(&call).unwrap_err().problem().code, code);
            assert_eq!(writes_of(&device), []);

            // A stage changes one unit after another, so it is refused too.
            device.add_virtual("/P/vs", &["/Common/http"]);
            let estate = blocking::Estate::new(adaptor.clone(), vec![]);
            let stage = blocking::Stage {
                name: "one".into(),
                devices: vec!["east-a".into()],
            };
            let mut tx = estate.transaction("in-place", &stage);
            tx.edit_each(|_, tx| {
                tx.set(
                    &policy,
                    &["enforcement-mode"],
                    Value::Text("transparent".into()),
                );
                tx.activation(&policy, bigip_control::Activation::InPlace);
                let server = ObjectRef::new("ltm/virtual", "/P/vs");
                tx.set(&server, &["description"], Value::Text("new".into()));
            })?;
            assert_eq!(tx.prepare(&call).unwrap_err().problem().code, code);
            assert_eq!(writes_of(&device), []);
        }
    }
    Ok(())
}

/// The plan finds the LTM policy, because the transaction does not name it.
#[test]
fn a_change_of_the_waf_policy_alone_commits_and_goes_back() -> Result<(), Error> {
    let call = Call::new();
    for (device, adaptor) in each_carrier()? {
        let used = || device.ltm_policy_waf("/P/lp", "r1", "0").unwrap();
        let outcome = change_waf(&adaptor)?.commit(&call)?;
        assert!(outcome.is_committed());
        assert_ne!(used(), WAF);
        assert!(outcome.revert(&call)?.is_committed());
        assert_eq!(used(), WAF);
    }
    Ok(())
}

fn writes_of(device: &Device) -> Vec<(String, String)> {
    let state = device.state();
    let log = state.log.iter().filter(|(method, text)| match &**method {
        "GET" => false,
        "TMSH" => !text.contains("list ") && !text.contains("show "),
        _ => true,
    });
    log.cloned().collect()
}

#[test]
fn a_waf_copy_is_refused_where_a_device_group_synchronises_waf_policies() -> Result<(), Error> {
    let call = Call::new();
    for (device, adaptor) in each_carrier()? {
        device.state().asm_sync = Some("enabled");
        let mut tx = change_waf(&adaptor)?;
        tx.load(&call)?;
        let blockers = tx.preview().blockers;
        let codes: Vec<_> = blockers.iter().map(|one| &*one.code).collect();
        assert_eq!(codes, ["bigip.copy.synchronised"]);
        for part in ["asm-sync", "/Common/pair", WAF] {
            assert!(blockers[0].message.contains(part), "{}", blockers[0]);
        }
        for error in [
            tx.commit(&call).unwrap_err(),
            change_waf(&adaptor)?.prepare(&call).unwrap_err(),
        ] {
            assert_eq!(error.problem().code, "bigip.copy.synchronised");
        }
        assert_eq!(writes_of(&device), []);

        // A group without the setting does not stop the change.
        device.state().asm_sync = Some("disabled");
        let outcome = change_waf(&adaptor)?.commit(&call)?;
        assert!(outcome.is_committed());
        // The revert makes no copy, so it goes on after the setting changed.
        device.state().asm_sync = Some("enabled");
        assert!(outcome.revert(&call)?.is_committed());
        let used = device.ltm_policy_waf("/P/lp", "r1", "0");
        assert_eq!(used.as_deref(), Some(WAF));
    }
    Ok(())
}

#[test]
fn a_waf_copy_is_refused_when_the_synchronisation_is_not_known() -> Result<(), Error> {
    let call = Call::new();
    for (device, adaptor) in each_carrier()? {
        let refused = |tx: Result<blocking::Transaction, Error>| {
            let error = tx?.commit(&call).unwrap_err();
            assert_eq!(error.problem().code, "bigip.copy.sync-unread");
            assert!(error.problem().message.contains("cannot be read"));
            assert_eq!(writes_of(&device), []);
            Ok::<_, Error>(())
        };
        // A group that does not show the setting.
        device.state().asm_sync = Some("");
        refused(change_waf(&adaptor))?;
        device.state().asm_sync = None;
        for (method, text) in [
            ("GET", "/mgmt/tm/cm/device-group"),
            ("TMSH", "list /cm device-group"),
        ] {
            for _ in 0..4 {
                device.fault_at(method, text, Point::Reply(403, "not permitted"));
            }
        }
        refused(change_waf(&adaptor))?;
    }
    Ok(())
}

/// The setting changes between the preview and the commit.
#[test]
fn a_waf_synchronisation_that_starts_after_the_preview_stops_the_commit() -> Result<(), Error> {
    let call = Call::new();
    for (device, adaptor) in each_carrier()? {
        let mut tx = change_waf(&adaptor)?;
        tx.load(&call)?;
        assert_eq!(tx.preview().blockers, []);
        device.state().asm_sync = Some("enabled");
        let error = tx.commit(&call).unwrap_err();
        assert_eq!(error.problem().code, "bigip.copy.synchronised");
        assert_eq!(writes_of(&device), []);
    }
    Ok(())
}

/// The request that makes the copy.
const ACCESS_STAGE: (&str, &str) = ("PATCH", "/mgmt/tm/transaction/5");
const WAF_STAGE: (&str, &str) = ("POST", "/mgmt/tm/asm/tasks/import-policy");

/// Starts a change through a copy of an Access profile or of a WAF policy, and loses the
/// reply to the request that makes the copy.
fn lose_the_stage(
    waf: bool,
    point: Point,
) -> Result<(Device, blocking::Adaptor, bigip_control::RunRef), Error> {
    let device = Device::default();
    let adaptor = open(&device)?;
    let mut tx = adaptor.device("east-a")?.transaction(Some("copy"));
    let (method, path) = if waf {
        let fields = json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]});
        device.add_waf_policy_at("wpid", WAF, &fields);
        device.add_ltm_policy("/P/lp", &[("r1", "0", WAF)]);
        let policy = ObjectRef::new("asm/policy", WAF);
        let mode = Value::Text("transparent".into());
        tx.set(&policy, &["enforcement-mode"], mode);
        tx.activation(&policy, bigip_control::Activation::Copy);
        WAF_STAGE
    } else {
        device.add_access_profile(PROFILE, 4);
        device.add_access_policy(PROFILE, "/P/portal_ap", &[(ENTRY, "Start")]);
        device.add_virtual("/P/vs", &["/Common/http", PROFILE]);
        let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
        tx.set(&item, &["caption"], Value::Text("Begin".into()));
        let profile = ObjectRef::new("apm/profile/access", PROFILE);
        tx.activation(&profile, bigip_control::Activation::Copy);
        ACCESS_STAGE
    };
    device.fault_at(method, path, point);
    let Error::InDoubt(doubt) = tx.commit(&Call::new()).unwrap_err() else {
        panic!("waf {waf} {point:?}: the reply was lost");
    };
    Ok((device, adaptor, doubt.run))
}

fn has_copy(device: &Device, waf: bool) -> bool {
    let state = device.state();
    if waf {
        state.waf.by_id.len() > 1
    } else {
        state.access.len() > 1
    }
}

/// An absent copy is proof only when the request that makes it can no longer take
/// effect.
#[test]
fn an_absent_copy_stays_in_doubt_while_it_can_still_appear() -> Result<(), Error> {
    let call = Call::new();
    for waf in [false, true] {
        let (device, adaptor, run) = lose_the_stage(waf, Point::AfterSend)?;
        // The device forgets the transaction, as after a restart of its REST service.
        let forget = HttpRequest::new("DELETE", ACCESS_STAGE.1);
        device.exchange(&call, &forget)?;
        adaptor.recover(&call)?;
        let state = adaptor.run(&run.to_string())?.status()?.state;
        assert_eq!(state, "in-doubt", "waf {waf}");
        assert!(!has_copy(&device, waf), "waf {waf}");

        let (device, adaptor, run) = lose_the_stage(waf, Point::AfterApply)?;
        adaptor.recover(&call)?;
        let state = adaptor.run(&run.to_string())?.status()?.state;
        assert_ne!(state, "in-doubt", "waf {waf}");
        assert_ne!(state, "not-committed", "waf {waf}");
        assert!(has_copy(&device, waf), "waf {waf}");
    }
    Ok(())
}

/// The recovery deletes the open transaction before it makes the copy again, so the
/// first request cannot take effect later.
#[test]
fn the_recovery_closes_the_open_transaction_of_an_access_copy() -> Result<(), Error> {
    let (device, adaptor, run) = lose_the_stage(false, Point::AfterSend)?;
    adaptor.recover(&Call::new())?;
    let deleted = ("DELETE".to_owned(), ACCESS_STAGE.1.to_owned());
    assert!(device.state().log.contains(&deleted));
    let state = adaptor.run(&run.to_string())?.status()?.state;
    assert_eq!(state, "committed");
    assert_eq!(device.state().access.len(), 2, "the profile and one copy");
    Ok(())
}

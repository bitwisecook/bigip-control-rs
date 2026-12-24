// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A stage whose devices change an access profile in place, before the switch,
//! and where the second of three devices refuses its switch, or the stage is
//! aborted before the decision. With the policy `revert`, each device gets its
//! earlier access policy again, also a device that never switched.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use bigip_control::blocking::{
    Adaptor, Estate, EstateState, Phase, PreparedEstate, Providers, ReleasePolicy, Stage,
};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::{Connection, HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Class, Error, ObjectRef, Problem};
use bigip_object::Value;
use bigip_transport_fixture::{Device, Point};
use serde_json::json;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const WAF: &str = "/P/waf1";
const PROFILE: &str = "/P/portal";
const ENTRY: &str = "/P/portal_ent";
const ITEM: &str = "/mgmt/tm/apm/policy/policy-item/";
const DRAFT: &str = "/mgmt/tm/ltm/policy";
const COMMIT: &str = "/mgmt/tm/transaction/";
const NAMES: [&str; 3] = ["a", "b", "c"];

/// What happens during the undo.
#[derive(Clone, Copy, PartialEq)]
enum Event {
    Nothing,
    /// Another writer changes the access policy of `b`.
    Outside,
    /// The first commit of the undo on `b` fails at this point.
    Commit(Point),
    /// As `Commit`, and then `b` does not answer.
    Lost(Point),
}

struct Lab {
    devices: [Device; 3],
    /// The device of each write of the access policy after the prepare.
    writes: Mutex<Vec<&'static str>>,
    prepared: AtomicBool,
    /// `b` does not answer.
    dead: AtomicBool,
    event: Mutex<Event>,
}

impl Lab {
    fn captions(&self) -> [String; 3] {
        [0, 1, 2].map(|index| {
            let state = self.devices[index].state();
            state.access_objects.items[ENTRY].clone()
        })
    }

    /// Whether traffic of each device uses the first WAF policy.
    fn on_first_waf(&self) -> [bool; 3] {
        [0, 1, 2]
            .map(|index| self.devices[index].ltm_policy_waf("/P/lp", "r1", "0") == Some(WAF.into()))
    }
}

struct Line(Arc<Lab>, usize);

impl HttpExchange for Line {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let Self(lab, index) = self;
        let device = &lab.devices[*index];
        if !lab.prepared.load(SeqCst) {
            return device.exchange(call, request);
        }
        let is =
            |method: &str, path: &str| request.method == method && request.path.starts_with(path);
        if is("PATCH", ITEM) {
            lab.writes.lock().unwrap().push(NAMES[*index]);
        }
        if NAMES[*index] == "b" {
            if lab.dead.load(SeqCst) {
                let text = "no answer";
                return Err(Problem::new(
                    Class::Unavailable,
                    "bigip.transport.not-sent",
                    text,
                ));
            }
            let mut event = lab.event.lock().unwrap();
            if is("POST", DRAFT) {
                device.fault("POST", DRAFT, false);
                if *event == Event::Outside {
                    let mut state = device.state();
                    state
                        .access_objects
                        .items
                        .insert(ENTRY.into(), "Theirs".into());
                    state.generation += 1;
                }
            }
            if let Event::Commit(point) | Event::Lost(point) = *event
                && is("PATCH", COMMIT)
                && lab.writes.lock().unwrap().contains(&"b")
            {
                device.fault_at("PATCH", COMMIT, point);
                lab.dead.store(matches!(*event, Event::Lost(_)), SeqCst);
                *event = Event::Nothing;
            }
        }
        device.exchange(call, request)
    }
}

fn device() -> Device {
    let device = Device::with_pool(POOL, &[(WEB1, 2)]);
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

/// A URL with a field that a create cannot give back.
fn add_url(device: &Device) {
    let url = json!({"id": "u1", "name": "/a", "protocol": "http", "isAllowed": true,
        "urlContentProfiles": [{"headerName": "*", "headerValue": "*", "type": "json"}]});
    let mut state = device.state();
    let parts = &mut state.waf.by_id.get_mut("wpid").unwrap().parts;
    parts.insert("urls".into(), vec![url]);
}

fn lab(event: Event) -> Result<(Arc<Lab>, Estate), Error> {
    let lab = Arc::new(Lab {
        devices: NAMES.map(|_| device()),
        writes: Mutex::default(),
        prepared: AtomicBool::new(false),
        dead: AtomicBool::new(false),
        event: Mutex::new(event),
    });
    let drivers = [0, 1, 2].map(|index| {
        let line = Line(lab.clone(), index);
        (NAMES[index], RestDriver::new(Connection::exchange(line)))
    });
    let estate = Estate::new(Adaptor::open(drivers, Providers::in_memory())?, vec![]);
    Ok((lab, estate))
}

fn prepare(estate: &Estate, policy: ReleasePolicy) -> Result<PreparedEstate, Error> {
    let stage = Stage {
        name: "all".into(),
        devices: NAMES.map(String::from).into(),
    };
    let mut tx = estate.transaction("release", &stage);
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
    })?;
    tx.prepare(&Call::new())
}

fn run(event: Event) -> Result<(Arc<Lab>, Estate, String, Error), Error> {
    let (lab, estate) = lab(event)?;
    let prepared = prepare(&estate, ReleasePolicy::Revert)?;
    assert_eq!(lab.captions(), ["Begin"; 3], "in place, before the switch");
    let id = prepared.id().to_owned();
    lab.prepared.store(true, SeqCst);
    let error = prepared.commit(&Call::new()).unwrap_err();
    Ok((lab, estate, id, error))
}

/// The part of the message after the policy.
fn left(error: &Error) -> String {
    let message = &error.problem().message;
    let (refusal, left) = message.split_once("; policy revert; ").unwrap();
    assert_eq!(refusal, "b refused after the decision");
    left.into()
}

fn phases(estate: &Estate, id: &str) -> Result<[Phase; 3], Error> {
    let status = estate.status(id)?;
    Ok([0, 1, 2].map(|index| status.participants[index].1))
}

#[test]
fn each_device_gets_its_access_policy_again_in_reverse_order() -> Result<(), Error> {
    let (lab, estate, id, error) = run(Event::Nothing)?;
    assert!(matches!(error, Error::Partial(_)), "{error:?}");
    assert_eq!(left(&error), "no device keeps the change");
    assert_eq!(lab.captions(), ["Start"; 3]);
    assert_eq!(lab.on_first_waf(), [true; 3]);
    assert_eq!(*lab.writes.lock().unwrap(), ["c", "b", "a"]);
    assert_eq!(estate.status(&id)?.state, EstateState::Partial);
    assert_eq!(phases(&estate, &id)?, [Phase::Reverted; 3]);
    Ok(())
}

#[test]
fn a_change_of_another_writer_stays_and_stops_the_devices_before_it() -> Result<(), Error> {
    let (lab, estate, id, error) = run(Event::Outside)?;
    let left = left(&error);
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    let kept = format!(
        "not switched back: a; b keeps the changes from before its switch: {item}; b did not go back: bigip.preview.changed: "
    );
    assert!(left.starts_with(&kept), "{left}");
    assert_eq!(lab.captions(), ["Begin", "Theirs", "Start"]);
    assert_eq!(lab.on_first_waf(), [false, true, true]);
    assert_eq!(*lab.writes.lock().unwrap(), ["c"]);
    assert_eq!(estate.status(&id)?.state, EstateState::Partial);
    let phases = phases(&estate, &id)?;
    assert_eq!(phases, [Phase::Switched, Phase::Refused, Phase::Reverted]);
    Ok(())
}

#[test]
fn recovery_goes_on_from_an_undo_in_doubt() -> Result<(), Error> {
    for (point, arrived) in [(Point::AfterApply, true), (Point::AfterSend, false)] {
        let (lab, estate, id, error) = run(Event::Commit(point))?;
        assert!(matches!(error, Error::InDoubt(_)), "{error:?}");
        assert_eq!(estate.status(&id)?.state, EstateState::Decided);
        assert_eq!(phases(&estate, &id)?[1], Phase::InDoubt);

        let settled = estate.recover(&Call::new())?;
        assert_eq!(settled[0].state, EstateState::Partial);
        // A commit that never arrived is not sent again, so `b` keeps the
        // change, and `a` its switch.
        let (captions, writes) = if arrived {
            (["Start"; 3], &["c", "b", "a"][..])
        } else {
            (["Begin", "Begin", "Start"], &["c", "b"][..])
        };
        assert_eq!(lab.captions(), captions, "{point:?}");
        assert_eq!(*lab.writes.lock().unwrap(), writes, "nothing goes twice");
    }
    Ok(())
}

/// What the status says that this device keeps.
fn keeps(name: &str) -> String {
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    format!("{name} keeps the changes from before its switch: {item}")
}

/// What the status says when a change of this device has no result.
fn unknown(name: &str) -> String {
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    format!("the result on {name} is not known: {item}")
}

/// The message of the first failure, as the journal keeps it.
fn noted(estate: &Estate, id: &str) -> Result<Option<String>, Error> {
    Ok(estate.status(id)?.first_failure.map(|failure| failure.2))
}

#[test]
fn a_stop_undoes_the_changes_in_place_only_with_the_policy_revert() -> Result<(), Error> {
    let all = NAMES.map(keeps).join("; ");
    for (policy, caption, writes, note) in [
        (ReleasePolicy::Revert, "Start", &["c", "b", "a"][..], None),
        (ReleasePolicy::Hold, "Begin", &[], Some(all.clone())),
        (ReleasePolicy::Retry, "Begin", &[], Some(all.clone())),
    ] {
        let (lab, estate) = lab(Event::Nothing)?;
        let prepared = prepare(&estate, policy)?;
        lab.prepared.store(true, SeqCst);
        let id = prepared.id().to_owned();
        let stopped = prepared.stop()?;
        assert_eq!(stopped.state, EstateState::Aborted);
        assert_eq!(stopped.first_failure.map(|failure| failure.2), note);
        assert_eq!(noted(&estate, &id)?, note, "{policy:?}");
        assert_eq!(lab.captions(), [caption; 3], "{policy:?}");
        assert_eq!(lab.on_first_waf(), [true; 3]);
        assert_eq!(*lab.writes.lock().unwrap(), writes);
    }
    Ok(())
}

#[test]
fn a_failed_prepare_undoes_or_names_the_devices_that_changed() -> Result<(), Error> {
    for (policy, captions, kept) in [
        (ReleasePolicy::Revert, ["Start"; 3], None),
        (
            ReleasePolicy::Hold,
            ["Begin", "Start", "Begin"],
            Some([keeps("a"), keeps("c")].join("; ")),
        ),
    ] {
        let (lab, estate) = lab(Event::Nothing)?;
        for _ in 0..8 {
            lab.devices[1].fault("PATCH", ITEM, false);
        }
        let error = prepare(&estate, policy).err().unwrap();
        assert_eq!(lab.captions(), captions, "{policy:?}: {error:?}");
        let message = &error.problem().message;
        match kept {
            Some(kept) => assert!(message.ends_with(&format!("; {kept}")), "{message}"),
            None => assert!(!message.contains("keeps"), "{message}"),
        }
        let settled = estate.recover(&Call::new())?;
        assert!(settled.is_empty(), "the stage is final: {settled:?}");
    }
    Ok(())
}

#[test]
fn an_abort_leaves_the_change_of_another_writer() -> Result<(), Error> {
    let (lab, estate) = lab(Event::Nothing)?;
    let prepared = prepare(&estate, ReleasePolicy::Revert)?;
    lab.prepared.store(true, SeqCst);
    {
        let mut state = lab.devices[1].state();
        let items = &mut state.access_objects.items;
        items.insert(ENTRY.into(), "Theirs".into());
        state.generation += 1;
    }
    let id = prepared.id().to_owned();
    assert_eq!(prepared.stop()?.state, EstateState::Aborted);
    let note = noted(&estate, &id)?.unwrap();
    let kept = format!(
        "{}; {}; b did not go back: bigip.preview.changed: ",
        keeps("a"),
        keeps("b")
    );
    assert!(note.starts_with(&kept), "{note}");
    assert_eq!(lab.captions(), ["Begin", "Theirs", "Start"]);
    assert_eq!(*lab.writes.lock().unwrap(), ["c"]);
    let phases = phases(&estate, &id)?;
    assert_eq!(phases, [Phase::Aborted, Phase::Aborted, Phase::Reverted]);
    Ok(())
}

#[test]
fn recovery_goes_on_from_an_abort_whose_undo_is_in_doubt() -> Result<(), Error> {
    for (point, arrived) in [(Point::AfterApply, true), (Point::AfterSend, false)] {
        let (lab, estate) = lab(Event::Commit(point))?;
        let prepared = prepare(&estate, ReleasePolicy::Revert)?;
        lab.prepared.store(true, SeqCst);
        let id = prepared.id().to_owned();
        let error = prepared.stop().unwrap_err();
        assert!(matches!(error, Error::InDoubt(_)), "{error:?}");
        let kept = [keeps("a"), keeps("b")].join("; ");
        let message = &error.problem().message;
        let doubt = [keeps("a"), unknown("b")].join("; ");
        assert!(message.ends_with(&doubt), "{message}");
        assert!(!estate.status(&id)?.state.is_final());

        let settled = estate.recover(&Call::new())?;
        assert_eq!(settled[0].state, EstateState::Aborted);
        // An undo that never arrived is not sent again.
        let (captions, writes) = if arrived {
            (["Start"; 3], &["c", "b", "a"][..])
        } else {
            (["Begin", "Begin", "Start"], &["c", "b"][..])
        };
        assert_eq!(lab.captions(), captions, "{point:?}");
        assert_eq!(*lab.writes.lock().unwrap(), writes, "nothing goes twice");
        let note = noted(&estate, &id)?;
        assert_eq!(note.is_none(), arrived, "{note:?}");
        assert!(note.is_none_or(|note| note.starts_with(&kept)));
        let again = estate.recover(&Call::new())?;
        assert!(again.is_empty(), "{again:?}");
    }
    Ok(())
}

#[test]
fn a_step_without_a_way_back_stops_the_stage_before_any_prepare() -> Result<(), Error> {
    let (lab, estate) = lab(Event::Nothing)?;
    add_url(&lab.devices[2]);
    let stage = Stage {
        name: "all".into(),
        devices: NAMES.map(String::from).into(),
    };
    let edit = |accept: bool| {
        let mut tx = estate.transaction(if accept { "accepted" } else { "refused" }, &stage);
        tx.edit_each(|name, tx| {
            let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
            tx.set(&item, &["caption"], Value::Text("Begin".into()));
            if name == "c" {
                tx.delete(&ObjectRef::new("asm/policy", WAF).part("asm/policy/url", "http:/a"));
                if accept {
                    tx.accept_irreversible();
                }
            } else {
                let waf = ObjectRef::new("asm/policy", WAF);
                let mode = Value::Text("transparent".into());
                tx.set(&waf, &["enforcement-mode"], mode);
            }
        })?;
        tx.prepare(&Call::new())
    };
    let refused = edit(false).err().unwrap();
    assert_eq!(refused.problem().code, "bigip.qualify.irreversible");
    assert_eq!(lab.captions(), ["Start"; 3], "no device changed");
    edit(true)?.stop()?;
    Ok(())
}

#[test]
fn a_person_closes_a_stage_whose_undo_has_no_result() -> Result<(), Error> {
    for (point, caption) in [(Point::AfterApply, "Start"), (Point::AfterSend, "Begin")] {
        let (lab, estate) = lab(Event::Lost(point))?;
        let call = Call::new();
        let prepared = prepare(&estate, ReleasePolicy::Revert)?;
        lab.prepared.store(true, SeqCst);
        let id = prepared.id().to_owned();
        prepared.stop().unwrap_err();
        assert!(!estate.recover(&call)?[0].state.is_final());

        let nobody = estate.close(&call, &id, " ", "b is gone").unwrap_err();
        assert_eq!(nobody.problem().class, Class::Invalid);
        let status = estate.close(&call, &id, "dana", "b is gone")?;
        assert_eq!(
            (status.state, status.decided),
            (EstateState::Partial, false)
        );
        let closed = status.closed.as_ref().unwrap();
        assert_eq!((&*closed.actor, &*closed.reason), ("dana", "b is gone"));
        let note = [keeps("a"), unknown("b")].join("; ");
        assert_eq!(noted(&estate, &id)?, Some(note));
        assert_eq!(estate.close(&call, &id, "lee", "again")?, status);
        assert_eq!(estate.recover(&call)?, []);

        // The device comes back. Its run settles and sends no change.
        lab.dead.store(false, SeqCst);
        let settled = estate.adaptor().recover(&call)?;
        assert!(
            settled.iter().all(|run| run.state != "in-doubt"),
            "{settled:?}"
        );
        assert_eq!(lab.captions(), ["Begin", caption, "Start"], "{point:?}");
        assert_eq!(*lab.writes.lock().unwrap(), ["c", "b"]);

        // An undo that stored the caption and did not apply it names the apply,
        // and a new plan for the profile stops.
        let stored = point == Point::AfterApply;
        let message = &settled[0].cause.as_ref().unwrap().message;
        let apply = format!("; not completed: apply apm profile access {PROFILE}");
        assert_eq!(message.ends_with(&apply), stored, "{message}");
        let mut tx = estate.adaptor().device("b")?.transaction(None);
        let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
        tx.set(&item, &["caption"], Value::Text("Next".into()));
        tx.load(&call)?;
        let blockers = tx.check();
        let pending = blockers.iter().any(|b| b.code == "bigip.cycle.pending");
        assert_eq!(pending, stored, "{blockers:?}");
        assert_eq!(estate.status(&id)?, status);
    }
    Ok(())
}

#[test]
fn a_prepare_without_a_result_does_not_go_on_after_a_person_closed_its_stage() -> Result<(), Error>
{
    for (point, caption) in [(Point::AfterApply, "Begin"), (Point::AfterSend, "Start")] {
        let (lab, estate) = lab(Event::Lost(point))?;
        let call = Call::new();
        lab.prepared.store(true, SeqCst);
        let error = prepare(&estate, ReleasePolicy::Hold).err().unwrap();
        let recovered = estate.recover(&call)?;
        assert!(!recovered[0].state.is_final(), "{error:?}");
        let status = estate.close(&call, &recovered[0].id, "dana", "b is gone")?;
        let message = status.first_failure.unwrap().2;
        let note = [keeps("a"), unknown("b"), keeps("c")].join("; ");
        assert!(message.ends_with(&note), "{message}");

        lab.dead.store(false, SeqCst);
        let settled = estate.adaptor().recover(&call)?;
        assert!(
            settled.iter().all(|run| run.state != "in-doubt"),
            "{settled:?}"
        );
        assert_eq!(lab.captions(), ["Begin", caption, "Begin"], "{point:?}");
        let device = lab.devices[1].state();
        assert_eq!(device.waf.by_id.len(), 1, "no copy of the WAF policy");
        let locks = device.data_groups.keys();
        assert_eq!(locks.filter(|name| name.contains("bigip_lock_")).count(), 0);
    }
    Ok(())
}

#[test]
fn an_abort_names_an_accepted_step_without_a_way_back_and_undoes_the_others() -> Result<(), Error> {
    let (lab, estate) = lab(Event::Nothing)?;
    add_url(&lab.devices[2]);
    let stage = Stage {
        name: "all".into(),
        devices: NAMES.map(String::from).into(),
    };
    let waf = ObjectRef::new("asm/policy", WAF);
    let url = waf.clone().part("asm/policy/url", "http:/a");
    let mut tx = estate.transaction("release", &stage);
    tx.edit_each(|name, tx| {
        let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
        tx.set(&item, &["caption"], Value::Text("Begin".into()));
        if name == "c" {
            tx.activation(&waf, bigip_control::Activation::InPlace);
            tx.delete(&url);
            tx.accept_irreversible();
        }
        let pool = ObjectRef::new("ltm/pool", POOL);
        tx.edit(&pool, |pool| {
            pool.member(WEB1).set_ratio(7);
        });
    })?;
    let prepared = tx.prepare(&Call::new())?;
    assert_eq!(lab.captions(), ["Begin"; 3]);
    let id = prepared.id().to_owned();
    lab.prepared.store(true, SeqCst);
    assert_eq!(prepared.stop()?.state, EstateState::Aborted);
    assert_eq!(lab.captions(), ["Start", "Start", "Begin"]);
    assert_eq!(*lab.writes.lock().unwrap(), ["b", "a"]);
    let note = noted(&estate, &id)?.unwrap();
    assert!(
        note.starts_with("c keeps the changes from before its switch: "),
        "{note}"
    );
    let item = ObjectRef::new("apm/policy/policy-item", ENTRY);
    for text in [
        item.to_string(),
        url.to_string(),
        "c did not go back: bigip.".into(),
    ] {
        assert!(note.contains(&text), "{note}");
    }
    let phases = phases(&estate, &id)?;
    assert_eq!(phases, [Phase::Reverted, Phase::Reverted, Phase::Aborted]);
    Ok(())
}

fn waf_stage(estate: &Estate, policy: ReleasePolicy) -> Result<PreparedEstate, Error> {
    let stage = Stage {
        name: "all".into(),
        devices: NAMES.map(String::from).into(),
    };
    let mut tx = estate.transaction("release", &stage);
    tx.policy(policy);
    tx.edit_each(|_, tx| {
        let mode = Value::Text("transparent".into());
        tx.set(
            &ObjectRef::new("asm/policy", WAF),
            &["enforcement-mode"],
            mode,
        );
    })?;
    tx.prepare(&Call::new())
}

/// The draft of the switch of `b` is gone, and the LTM policy has a new revision, as
/// after each draft.
fn without_draft(lab: &Lab) {
    let mut state = lab.devices[1].state();
    let before = state.ltm_policies.len();
    state
        .ltm_policies
        .retain(|name, _| !name.contains("/Drafts/"));
    assert!(state.ltm_policies.len() < before);
    state.generation += 1;
    let generation = json!(state.generation);
    state.ltm_policies.get_mut("/P/lp").unwrap()["generation"] = generation;
}

#[test]
fn a_second_try_plans_from_what_the_device_has_now() -> Result<(), Error> {
    let (lab, estate) = lab(Event::Nothing)?;
    let prepared = waf_stage(&estate, ReleasePolicy::Retry)?;
    let id = prepared.id().to_owned();
    without_draft(&lab);
    prepared.commit(&Call::new())?;
    assert_eq!(lab.on_first_waf(), [false; 3]);
    assert_eq!(estate.status(&id)?.state, EstateState::Committed);
    let note = noted(&estate, &id)?.unwrap();
    assert!(note.ends_with("; the second try on b committed"), "{note}");
    Ok(())
}

#[test]
fn a_second_try_names_the_object_that_another_writer_changed() -> Result<(), Error> {
    let (lab, estate) = lab(Event::Nothing)?;
    let prepared = waf_stage(&estate, ReleasePolicy::Retry)?;
    let id = prepared.id().to_owned();
    without_draft(&lab);
    lab.devices[1]
        .state()
        .ltm_policies
        .get_mut("/P/lp")
        .unwrap()["strategy"] = json!("/Common/all-match");
    let error = prepared.commit(&Call::new()).unwrap_err();
    assert!(matches!(error, Error::Partial(_)), "{error:?}");
    assert_eq!(lab.on_first_waf(), [false, true, true]);
    let note = noted(&estate, &id)?.unwrap();
    let second = "; the second try on b stopped: bigip.preview.changed: \
                  another writer changed ltm policy /P/lp after the review";
    assert!(note.contains(second), "{note}");
    Ok(())
}

/// The first try changed the access policy in place, so the second has only the rest.
#[test]
fn a_second_try_leaves_out_what_the_first_one_changed_in_place() -> Result<(), Error> {
    let (lab, estate) = lab(Event::Nothing)?;
    let prepared = prepare(&estate, ReleasePolicy::Retry)?;
    without_draft(&lab);
    prepared.commit(&Call::new())?;
    assert_eq!(lab.on_first_waf(), [false; 3]);
    assert_eq!(lab.captions(), ["Begin"; 3]);
    Ok(())
}

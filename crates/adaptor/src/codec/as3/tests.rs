// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bigip_call::secret::SecretLookup;
use bigip_secrets::SecretValue;
use serde_json::json;

use super::*;
use crate::port::Transactions as _;

const TENANT: &str = "Shop";
const PASSPHRASE: &str = "fixture-pass";
const TASK: &str = "7baae35a-a999-4028-945c-302e6e3dc4d4";

/// How the device takes the next deployment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Fault {
    #[default]
    None,
    /// The connection ends after AS3 took the request.
    LostReply,
    /// The device changes, and AS3 forgets the task.
    Restart,
    /// AS3 forgets the task, and the device did not change.
    RestartBefore,
    /// A competing change lands just as AS3 receives the request.
    TenantChanged,
    /// The task ends with this result.
    Result(u16, &'static str, &'static str),
}

/// The replies have the form that AS3 3.56.0 gives on 21.1.0.4.
#[derive(Default)]
struct State {
    fault: Fault,
    /// The tenant that AS3 stored, and the one that is on the device.
    stored: Option<Json>,
    device: Option<Json>,
    key: u32,
    tasks: Vec<Json>,
    /// Objects made by hand.
    by_hand: bool,
    dry_runs: u32,
    deployments: Vec<Json>,
    /// The files in the folder that AS3 writes to.
    files: BTreeSet<String>,
    has_no_shell: bool,
    /// Another program sends a request at the same time.
    other_request: bool,
    /// The partitions of other tenants.
    others: BTreeSet<String>,
    /// What the last request of any tenant left around the tenants.
    around: Json,
    /// The limit of the device for a script in seconds, 300 if not set.
    script_limit: Option<Json>,
    /// The next request also removes the other tenants, and its task tells it.
    loses_others: Option<bool>,
}

impl State {
    fn has_secret(tenant: &Json) -> bool {
        tenant.to_string().contains("ciphertext")
    }

    /// The difference between the device and a tenant.
    fn difference(&self, tenant: &Json) -> Vec<Json> {
        let entry = |kind: &str, path: &[&str], command: &str| json!({"kind": kind, "path": path, "command": command});
        let mut found = vec![];
        let pool = |tenant: &Json| tenant["A1"]["web"].clone();
        match &self.device {
            None => found.push(entry("N", &["/Shop/A1/web"], "ltm pool")),
            Some(now) if pool(now) != pool(tenant) => found.push(entry(
                "E",
                &["/Shop/A1/web", "properties", "members"],
                "ltm pool",
            )),
            Some(_) => {}
        }
        if self.device.is_some() && Self::has_secret(tenant) {
            let path = ["/Shop/A1/mon", "properties", "password"];
            found.push(entry("E", &path, "ltm monitor http"));
        }
        if self.by_hand {
            found.push(entry("D", &["/Shop/A1/by_hand"], "ltm rule"));
        }
        found
    }

    fn dry_run(&mut self, declaration: &Json) -> Json {
        self.dry_runs += 1;
        assert_eq!(declaration[TENANT]["controls"]["traceResponse"], true);
        let difference = self.difference(&declaration[TENANT]);
        let message = if difference.is_empty() {
            "no change"
        } else {
            "success"
        };
        json!({
            "results": [{"code": 200, "message": message, "dryRun": true, "tenant": TENANT}],
            "traces": {"ShopDiff": difference},
        })
    }

    /// The folder commands of the device shell.
    fn shell(&mut self, arguments: &str) -> Json {
        let mut output = String::new();
        if let Some((_, rest)) = arguments.split_once("rm -f -- '/var/config/rest/downloads/") {
            let name = rest.split('\'').next().unwrap();
            assert!(self.files.remove(name), "{name}");
        } else {
            assert!(arguments.contains("-type f"), "{arguments}");
            for name in &self.files {
                output = format!("{output}{name}\n");
            }
        }
        let result = format!("{output}\n__bigip_shell_status=0\n");
        json!({"kind": "tm:util:bash:runstate", "commandResult": result})
    }

    /// Runs a request, and gives the result of its task.
    fn run(&mut self, body: &Json) {
        if self.fault == Fault::TenantChanged {
            let competing = self.stored.as_mut().unwrap();
            competing["A1"]["web"]["members"][0]["servicePort"] = 82.into();
            self.device = Some(competing.clone());
            self.key += 1;
            let declaration = &body["declaration"];
            assert_ne!(
                declaration[TENANT]["optimisticLockKey"],
                format!("key-{}", self.key),
            );
            self.deployments.push(body.clone());
            self.tasks.push(json!({"id": TASK, "results": [{
                "code": 422,
                "message": "The hash you submitted does not match the hash on the current Tenant.",
                "tenant": TENANT,
                "declarationId": declaration["id"],
            }]}));
            return;
        }
        if body["declaration"][TENANT]["A1"].get("ca").is_some() {
            let made = ["_Shop_A1_ca", "_Shop_A1_probe", "waf.xml"];
            self.files.extend(made.map(str::to_owned));
        }
        if self.other_request {
            self.tasks.push(json!({"id": "other", "results": [
                {"code": 200, "message": "no change", "tenant": "Other", "declarationId": "x"}]}));
        }
        self.deployments.push(body.clone());
        let declaration = &body["declaration"];
        // AS3 does not read the tenant from the path here, so it removes all.
        let is_removal_of_all = body["action"] == "remove";
        let is_removal = declaration[TENANT]["A1"].is_null();
        let mut results = vec![];
        if is_removal_of_all || self.loses_others.is_some() {
            let others = std::mem::take(&mut self.others).into_iter();
            if self.loses_others != Some(false) {
                results.extend(
                    others.map(|name| json!({"code": 200, "message": "success", "tenant": name})),
                );
            }
        }
        let id = declaration["id"].as_str().unwrap_or("1798145754556");
        let mut message = "success";
        let is_lost = self.fault == Fault::RestartBefore;
        if is_removal && !is_lost {
            if self.stored.take().is_some() {
                self.device = None;
            } else {
                message = "no change";
            }
        } else if !is_lost {
            let mut tenant = declaration[TENANT].clone();
            tenant.as_object_mut().unwrap().remove("optimisticLockKey");
            self.device = Some(tenant.clone());
            if self.fault != Fault::Restart {
                self.stored = Some(tenant);
                self.key += 1;
            }
        }
        let result = match self.fault {
            Fault::Restart | Fault::RestartBefore => return,
            Fault::Result(code, message, response) => json!({
                "code": code, "message": message, "response": response,
                "tenant": [TENANT], "declarationId": id,
            }),
            _ => {
                json!({"code": 200, "message": message, "tenant": TENANT, "declarationId": id})
            }
        };
        results.push(result);
        self.tasks.push(json!({"id": TASK, "results": results}));
    }
}

#[derive(Clone, Default)]
struct Device(Arc<Mutex<State>>);

impl Device {
    fn edit(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.0.lock().unwrap());
    }
}

impl HttpExchange for Device {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let mut state = self.0.lock().unwrap();
        let body: Json = serde_json::from_slice(&request.body).unwrap_or_default();
        let missing = |text: &str| (404, json!({"code": 404, "message": text}));
        let own = format!("{DECLARE}/{TENANT}");
        let (status, body) = match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/mgmt/tm/sys/version") => (
                200,
                json!({"entries": {"version": {"nestedStats": {"entries": {
                    "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}
                }}}}}),
            ),
            ("GET", path) if path.starts_with("/mgmt/tm/cm/device") => (
                200,
                json!({"items": [{"selfDevice": true, "machineId": "edge"}]}),
            ),
            ("GET", SCRIPTS) => {
                let limit = state.script_limit.clone().unwrap_or(json!(300));
                (200, json!({"maxScriptRunTime": limit}))
            }
            ("GET", INFO) => (
                200,
                json!({"version": "3.56.0", "release": "10", "schemaCurrent": "3.56.0", "schemaMinimum": "3.0.0"}),
            ),
            ("GET", path) if path == format!("{PARTITIONS}?$select=name") => {
                let own = state.device.iter().map(|_| TENANT);
                let names = own
                    .chain(["Common"])
                    .chain(state.others.iter().map(String::as_str));
                let items: Vec<_> = names.map(|name| json!({"name": name})).collect();
                (200, json!({"items": items}))
            }
            ("GET", path) if path == format!("{PARTITIONS}/{TENANT}") => match &state.device {
                Some(_) => (200, json!({"name": TENANT})),
                None => missing("01020036:3: The requested folder (/Shop) was not found."),
            },
            ("GET", path) if path == format!("{own}?showHash=true") => match &state.stored {
                Some(tenant) => {
                    let mut tenant = tenant.clone();
                    tenant["optimisticLockKey"] = format!("key-{}", state.key).into();
                    let mut reply = json!({"class": "ADC", "id": "old", "schemaVersion": "3.50.0"});
                    let around = state.around.as_object().cloned().unwrap_or_default();
                    let reply_block = reply.as_object_mut().unwrap();
                    reply_block.extend(around);
                    reply_block.insert(TENANT.into(), tenant);
                    (200, reply)
                }
                None => missing("declaration in specified path not found"),
            },
            ("GET", TASKS) => (200, json!({"items": state.tasks})),
            ("GET", path) if path.starts_with(TASKS) => match state.tasks.last() {
                Some(task) => (200, task.clone()),
                None => missing("No record found with ID of"),
            },
            ("POST", "/mgmt/tm/util/bash") if state.has_no_shell => {
                (403, json!({"code": 403, "message": "not permitted"}))
            }
            ("POST", "/mgmt/tm/util/bash") => {
                (200, state.shell(body["utilCmdArgs"].as_str().unwrap()))
            }
            ("POST", path) if path == own => {
                assert_eq!(body["action"], "dry-run");
                (200, state.dry_run(&body["declaration"]))
            }
            ("POST", path) if path == format!("{own}?async=true") => {
                state.run(&body);
                if state.fault == Fault::LostReply {
                    return Err(Problem::new(
                        Class::Unavailable,
                        "fixture.lost",
                        "the connection ended",
                    )
                    .delivered(Delivery::MaybeDelivered));
                }
                let result = json!({"message": "Declaration successfully submitted", "code": 0});
                (202, json!({"id": TASK, "results": [result]}))
            }
            (method, path) => panic!("{method} {path}"),
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        })
    }

    fn protects_secrets(&self) -> bool {
        true
    }
}

#[derive(Default)]
struct Receipts(Mutex<Vec<Receipt>>);

impl Recorder for Receipts {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        let read = Receipt::from_json(&receipt.to_json());
        assert_eq!(read.as_ref(), Some(receipt));
        assert!(!receipt.to_json().to_string().contains(PASSPHRASE));
        self.0.lock().unwrap().push(receipt.clone());
        Ok(())
    }
}

fn codec(device: &Device) -> RestCodec<Device> {
    let resolver = |_: &SecretLookup| Ok(Some(SecretValue::from(PASSPHRASE.to_owned())));
    RestCodec::with_secrets(device.clone(), Arc::new(resolver))
}

fn action(port: u16, has_secret: bool) -> Action {
    let mut application = json!({
        "class": "Application",
        "web": {"class": "Pool", "members": [
            {"servicePort": port, "serverAddresses": ["192.0.2.11"]}]},
    });
    if has_secret {
        application["mon"] = json!({
            "class": "Monitor", "monitorType": "http",
            "passphrase": {"secret": "probe", "version": "1"},
        });
    }
    Action::Deploy(json!({
        "class": "ADC", "schemaVersion": "3.50.0",
        TENANT: {"class": "Tenant", "A1": application},
    }))
}

/// The unit for an action, from a review on the device and a fresh read.
fn unit(device: &Device, action: Action) -> Unit {
    let codec = codec(device);
    let call = Call::new();
    let key = model::key(TENANT).unwrap();
    let review = codec.as3_review(&call, &key, &action).unwrap();
    let view = crate::read_codec(&call, "lab", &codec, &Read::key(key.clone())).unwrap();
    let baseline = view.observation(&key).unwrap().clone();
    let request = Request {
        action,
        review: Some(review),
    };
    let plan = bigip_planner::plan(
        &BTreeMap::from([(key.clone(), baseline.clone())]),
        &[request.edit(key)],
    );
    assert_eq!(plan.blockers, vec![]);
    let units = codec.units(&ChangeSet {
        baselines: vec![baseline],
        operations: plan.operations,
    });
    let [unit] = <[_; 1]>::try_from(units.unwrap()).unwrap();
    assert_eq!(Unit::from_json(&unit.to_json()).unwrap(), unit);
    unit
}

fn submit(device: &Device, unit: &Unit) -> (Outcome, Receipts) {
    let receipts = Receipts::default();
    let outcome = codec(device).submit(&Call::new(), unit, "run", "attempt-1", &receipts);
    (outcome, receipts)
}

fn recover(device: &Device, unit: &Unit, receipts: &Receipts) -> Outcome {
    let receipt = receipts.0.lock().unwrap().last().cloned();
    codec(device).resolve(&Call::new(), unit, "run", "attempt-1", receipt.as_ref())
}

fn deployed(has_secret: bool) -> Device {
    let device = Device::default();
    let (outcome, _) = submit(&device, &unit(&device, action(80, has_secret)));
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    device
}

fn cause(outcome: Outcome) -> Problem {
    match outcome {
        Outcome::InDoubt { cause, .. } => cause,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_deployment_names_its_attempt_and_the_plan_has_no_secret() {
    let device = Device::default();
    let unit = unit(&device, action(80, true));
    assert!(is_protected(&unit) && unit.device_wide());
    assert_eq!(unit.needs[0].operation, "deploy@3.56.0-10");
    assert_eq!(unit.footprint, ["/Shop", "/Shop/A1/web"]);
    let [Step::Rest { body, .. }] = unit.steps.as_slice() else {
        panic!("{unit:?}");
    };
    assert_eq!(body["declaration"].get("id"), None);
    assert!(!unit.to_json().to_string().contains(PASSPHRASE));

    let (outcome, receipts) = submit(&device, &unit);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    let receipts = receipts.0.into_inner().unwrap();
    let task = |receipt: &Receipt| match receipt {
        Receipt::As3 { task, .. } => task.clone(),
        other => panic!("{other:?}"),
    };
    let tasks: Vec<_> = receipts.iter().map(task).collect();
    assert_eq!(tasks, [None, Some(TASK.to_owned())]);
    device.edit(|state| {
        let [sent] = state.deployments.as_slice() else {
            panic!("{:?}", state.deployments);
        };
        assert_eq!(sent["persist"], false);
        assert_eq!(sent["declaration"]["id"], "attempt-1");
        let secret = &sent["declaration"][TENANT]["A1"]["mon"]["passphrase"];
        assert_eq!(secret["ciphertext"], "Zml4dHVyZS1wYXNz");
    });
}

#[test]
fn a_change_has_the_lock_key_and_a_changed_tenant_is_not_sent() {
    let device = deployed(false);
    let unit = unit(&device, action(81, false));
    device.edit(|state| state.key += 1);
    let (outcome, _) = submit(&device, &unit);
    let Outcome::NotCommitted { proof, cause } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(
        (proof, &*cause.code),
        (Proof::Stale, "bigip.preview.changed")
    );
    device.edit(|state| {
        assert_eq!(state.deployments.len(), 1);
        state.key -= 1;
    });
    let (outcome, _) = submit(&device, &unit);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    device.edit(|state| {
        let tenant = &state.deployments[1]["declaration"][TENANT];
        assert_eq!(tenant["optimisticLockKey"], "key-1");
    });
}

#[test]
fn the_tenant_key_preserves_a_competing_change_at_submit() {
    let device = deployed(false);
    let unit = unit(&device, action(81, false));
    device.edit(|state| state.fault = Fault::TenantChanged);

    let (outcome, _) = submit(&device, &unit);
    let Outcome::Refused { problem, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(problem.code, "bigip.preview.changed");
    device.edit(|state| {
        let [_, sent] = state.deployments.as_slice() else {
            panic!("expected one initial and one stale submission");
        };
        assert_eq!(sent["declaration"][TENANT]["optimisticLockKey"], "key-1");
        assert_eq!(state.key, 2);
        for tenant in [&state.stored, &state.device] {
            let tenant = tenant.as_ref().unwrap();
            assert_eq!(tenant["A1"]["web"]["members"][0]["servicePort"], 82);
        }
    });
}

#[test]
fn the_task_of_the_attempt_settles_a_lost_reply() {
    let device = Device::default();
    let unit = unit(&device, action(80, false));
    device.edit(|state| state.fault = Fault::LostReply);
    let (outcome, receipts) = submit(&device, &unit);
    assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
    let outcome = recover(&device, &unit, &receipts);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    device.edit(|state| assert_eq!(state.deployments.len(), 1));
}

#[test]
fn only_a_recovery_compares_the_device_after_a_restart() {
    let device = deployed(false);
    let unit = unit(&device, action(81, false));
    device.edit(|state| {
        state.fault = Fault::Restart;
        state.tasks.clear();
        state.dry_runs = 0;
    });
    let (outcome, receipts) = submit(&device, &unit);
    assert!(cause(outcome).message.contains("recover the run"));
    device.edit(|state| assert_eq!(state.dry_runs, 0));
    let outcome = recover(&device, &unit, &receipts);
    let Outcome::Satisfied { readback } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(readback.drift, Vec::<String>::new());
    device.edit(|state| {
        assert_eq!((state.dry_runs, state.deployments.len()), (1, 2));
    });
}

#[test]
fn a_difference_after_a_restart_names_the_objects_and_stays_in_doubt() {
    let device = deployed(false);
    let unit = unit(&device, action(81, false));
    device.edit(|state| {
        state.fault = Fault::RestartBefore;
        state.tasks.clear();
    });
    let (_, receipts) = submit(&device, &unit);
    let cause = cause(recover(&device, &unit, &receipts));
    assert_eq!(cause.delivery, Delivery::MaybeDelivered);
    assert!(cause.message.contains("ltm pool /Shop/A1/web"));
}

/// The receipts of a request that AS3 took a long time ago.
fn long_ago(receipts: &Receipts) {
    for receipt in receipts.0.lock().unwrap().iter_mut() {
        if let Receipt::As3 { at: Some(at), .. } = receipt {
            *at -= LATE_CHANGE.as_secs();
        }
    }
}

#[test]
fn a_run_without_an_effect_ends_when_no_late_change_can_come() {
    let first = (Device::default(), action(80, false));
    let change = (deployed(false), action(81, false));
    let removal = (deployed(false), Action::Remove);
    for (device, action) in [first, change, removal] {
        let unit = unit(&device, action);
        device.edit(|state| {
            state.fault = Fault::RestartBefore;
            state.tasks.clear();
        });
        let (_, receipts) = submit(&device, &unit);
        cause(recover(&device, &unit, &receipts));
        long_ago(&receipts);
        // A script of this device can run longer, or nothing gives its limit.
        for limit in [json!(1800), json!(0), Json::Null] {
            device.edit(|state| state.script_limit = Some(limit));
            cause(recover(&device, &unit, &receipts));
        }
        device.edit(|state| state.script_limit = None);
        let outcome = recover(&device, &unit, &receipts);
        assert!(matches!(outcome, Outcome::Refused { .. }), "{outcome:?}");
    }

    // A comparison always shows a secret, so it proves nothing.
    let device = deployed(true);
    let unit = unit(&device, action(80, true));
    device.edit(|state| {
        state.fault = Fault::RestartBefore;
        state.tasks.clear();
    });
    let (_, receipts) = submit(&device, &unit);
    long_ago(&receipts);
    cause(recover(&device, &unit, &receipts));
}

#[test]
fn a_recovery_after_a_restart_removes_its_files_and_names_what_is_open() {
    let device = Device::default();
    let unit = unit(&device, action_with_files());
    device.edit(|state| state.fault = Fault::Restart);
    let (_, receipts) = submit(&device, &unit);
    let outcome = recover(&device, &unit, &receipts);
    // The stored declaration is there, but AS3 did not store this one.
    device.edit(|state| {
        let result = |dry_run| json!({"code": 200, "message": "success", "dryRun": dry_run, "tenant": TENANT});
        state.tasks = vec![
            json!({"id": "by-hand", "results": [{"code": "ECONNRESET", "message": "failed"}]}),
            json!({"id": "compared", "results": [result(true)]}),
            json!({"id": TASK, "results": [{"code": 0, "message": "task cancelled", "tenant": ""}]}),
        ];
    });
    let Outcome::Satisfied { readback } = &outcome else {
        panic!("{outcome:?}");
    };
    let audit = readback.audit.as_ref().unwrap();
    assert_eq!(audit.verdict, Verdict::Incomplete);
    assert_eq!(audit.fields[0].path, "/Shop stored declaration");

    // The odd task was there before the request.
    let mut receipt = receipts.0.lock().unwrap().last().unwrap().clone();
    if let Receipt::As3 {
        before: Some(before),
        ..
    } = &mut receipt
    {
        before.tasks.insert("by-hand".into());
    }
    let tidied = codec(&device).tidy(&Call::new(), &unit, "attempt-1", &receipt, &outcome);
    let Some(Receipt::As3 { files, .. }) = tidied else {
        panic!("{tidied:?}");
    };
    assert_eq!(
        files
            .iter()
            .filter(|one| one.state == FileState::Removed)
            .count(),
        2
    );
}

#[test]
fn a_restart_leaves_a_secret_open_or_the_run_in_doubt() {
    // The first deployment of the tenant has a pool, which is there now.
    let device = Device::default();
    let first = unit(&device, action(80, true));
    device.edit(|state| state.fault = Fault::Restart);
    let (_, receipts) = submit(&device, &first);
    let outcome = recover(&device, &first, &receipts);
    let Outcome::Satisfied { readback } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(
        readback.drift,
        ["/Shop/A1/mon password", "/Shop stored declaration"]
    );

    // Only the secret changes, so nothing proves that the device has it.
    let device = deployed(true);
    let only = unit(&device, action(80, true));
    device.edit(|state| {
        state.fault = Fault::Restart;
        state.tasks.clear();
    });
    let (_, receipts) = submit(&device, &only);
    let cause = cause(recover(&device, &only, &receipts));
    assert!(cause.message.contains("only secrets"), "{}", cause.message);
}

#[test]
fn each_failure_has_its_own_error_and_no_text_of_the_device() {
    let refused = [
        (
            503,
            "Error: Configuration operation in progress on device localhost",
            "bigip.as3.busy",
        ),
        (422, "declaration is invalid", "bigip.as3.invalid"),
        (422, "declaration failed", "bigip.commit.failed"),
        (
            500,
            "response=403 body={\"message\":\"Direct access to /mgmt/tm/util/ is not permitted.\"}",
            "bigip.as3.unsupported",
        ),
        (
            422,
            "The hash you submitted does not match the hash on the current Tenant.",
            "bigip.preview.changed",
        ),
    ];
    let text = "01070151:3: Rule [/Shop/A1/fixture-text] error";
    for (code, message, expected) in refused {
        let device = Device::default();
        let unit = unit(&device, action(80, false));
        device.edit(|state| state.fault = Fault::Result(code, message, text));
        let (outcome, _) = submit(&device, &unit);
        let Outcome::Refused { problem, .. } = outcome else {
            panic!("{message}: {outcome:?}");
        };
        assert_eq!(problem.code, expected);
        assert_eq!(problem.native.message_id.as_deref(), Some("01070151"));
        assert!(!format!("{problem:?}").contains("fixture-text"));
    }
    let device = Device::default();
    let unit = unit(&device, action(80, false));
    device.edit(|state| state.fault = Fault::Result(500, "something else", ""));
    assert_eq!(cause(submit(&device, &unit).0).code, "bigip.commit.unknown");
}

#[test]
fn a_removal_is_done_when_the_partition_is_gone() {
    let device = deployed(false);
    let removal = unit(&device, Action::Remove);
    device.edit(|state| state.fault = Fault::LostReply);
    let (outcome, receipts) = submit(&device, &removal);
    assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
    let outcome = recover(&device, &removal, &receipts);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    device.edit(|state| state.tasks.clear());
    let outcome = recover(&device, &removal, &receipts);
    assert!(matches!(outcome, Outcome::Satisfied { .. }), "{outcome:?}");

    // AS3 lost the stored declaration, so it says `no change`.
    let device = deployed(false);
    let removal = unit(&device, Action::Remove);
    device.edit(|state| state.stored = None);
    let receipt = Receipt::As3 {
        task: Some(TASK.into()),
        device: None,
        sent: true,
        at: None,
        partitions: None,
        before: None,
        files: vec![],
    };
    let request = checked(&removal).unwrap();
    let body = request.body_of("a");
    device.edit(|state| state.run(&body));
    let outcome = codec(&device).as3_settle(&Call::new(), &request, "a", &receipt, false);
    assert!(cause(outcome).message.contains("is still there"));
}

fn with_others() -> Device {
    let device = deployed(false);
    device.edit(|state| state.others = ["Blog", "Mail"].map(str::to_owned).into());
    device
}

/// AS3 keeps one declaration, so a request for another tenant changes the text
/// around this one.
#[test]
fn a_request_for_another_tenant_is_no_change_of_this_one() {
    let device = deployed(false);
    let key = model::key(TENANT).unwrap();
    let digest = || codec(&device).as3_digest(&Call::new(), &key).unwrap();
    let before = digest();
    let change = unit(&device, action(81, false));
    device.edit(|state| {
        state.around = json!({
            "id": "other", "schemaVersion": "3.0.0", "updateMode": "complete", "label": "other",
            "controls": {"archiveTimestamp": "2026-12-25T00:00:00.000Z"},
        });
    });
    assert_eq!(digest(), before);
    let (outcome, _) = submit(&device, &change);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");

    let mut undo = change.operations[0].clone();
    undo.change = undo.inverse.clone();
    let back = model::of_operation(&undo).unwrap().action;
    submit(&device, &unit(&device, back));
    device.edit(|state| {
        let sent = &state.deployments.last().unwrap()["declaration"];
        assert_eq!(sent["schemaVersion"], "3.56.0");
        assert_eq!(sent[TENANT]["A1"]["web"]["members"][0]["servicePort"], 80);
    });
}

#[test]
fn a_removal_leaves_the_other_tenants() {
    let device = with_others();
    let (outcome, _) = submit(&device, &unit(&device, Action::Remove));
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    device.edit(|state| {
        assert!(state.device.is_none());
        assert_eq!(state.others.len(), 2);
        // The device of this test does what AS3 does with the other form.
        state.run(&json!({"class": "AS3", "action": "remove", "persist": false}));
        assert!(state.others.is_empty());
    });
}

#[test]
fn a_loss_of_other_tenants_is_never_a_success() {
    for action in [Action::Remove, action(81, false)] {
        for is_in_task in [true, false] {
            let device = with_others();
            let unit = unit(&device, action.clone());
            device.edit(|state| state.loses_others = Some(is_in_task));
            let (outcome, receipts) = submit(&device, &unit);
            assert!(cause(outcome).message.contains("Blog, Mail"));
            let again = cause(recover(&device, &unit, &receipts));
            assert!(again.message.contains("Blog, Mail"));
        }
    }
    // The task is lost, and only the partitions show it.
    let device = with_others();
    let unit = unit(&device, Action::Remove);
    device.edit(|state| (state.loses_others, state.fault) = (Some(false), Fault::Restart));
    let (_, receipts) = submit(&device, &unit);
    device.edit(|state| state.tasks.clear());
    assert!(
        cause(recover(&device, &unit, &receipts))
            .message
            .contains("Blog, Mail")
    );
}

#[test]
fn a_review_names_objects_made_by_hand_and_the_version_of_as3() {
    let device = deployed(false);
    device.edit(|state| state.by_hand = true);
    let review = codec(&device)
        .as3_review(
            &Call::new(),
            &model::key(TENANT).unwrap(),
            &action(81, false),
        )
        .unwrap();
    assert_eq!(review.version, "3.56.0-10");
    assert_eq!(review.lock_key.as_deref(), Some("key-1"));
    let paths = |changes: &[ObjectChange]| -> Vec<String> {
        changes.iter().map(|one| one.path.clone()).collect()
    };
    assert_eq!(paths(&review.drift), ["/Shop/A1/by_hand"]);
    assert_eq!(paths(&review.changes), ["/Shop/A1/by_hand", "/Shop/A1/web"]);
}

fn action_with_files() -> Action {
    let Action::Deploy(mut declaration) = action(80, false) else {
        unreachable!()
    };
    let application = &mut declaration[TENANT]["A1"];
    application["ca"] = json!({"class": "CA_Bundle", "bundle": "invented text"});
    application["probe"] =
        json!({"class": "Monitor", "monitorType": "external", "script": "invented text"});
    application["waf"] = json!({"class": "WAF_Policy", "url": "https://192.0.2.1/waf.xml"});
    Action::Deploy(declaration)
}

#[test]
fn a_run_that_ends_after_the_wait_removes_its_files() {
    let device = Device::default();
    let unit = unit(&device, action_with_files());
    device.edit(|state| state.fault = Fault::RestartBefore);
    let (_, receipts) = submit(&device, &unit);
    // The restart also lost the list of tasks.
    device.edit(|state| state.tasks.clear());
    long_ago(&receipts);
    let outcome = recover(&device, &unit, &receipts);
    assert!(matches!(outcome, Outcome::Refused { .. }), "{outcome:?}");
    let last = receipts.0.lock().unwrap().last().unwrap().clone();
    let own_files = |device: &Device| {
        let mut count = 0;
        device.edit(|state| {
            count = state
                .files
                .iter()
                .filter(|name| name.contains("Shop"))
                .count();
        });
        count
    };
    assert_eq!(own_files(&device), 2);

    // Another request of AS3 can use a file with the same name.
    let tidy = || codec(&device).tidy(&Call::new(), &unit, "attempt-1", &last, &outcome);
    let other = json!({"id": "other", "results": [{"code": 0, "message": "in progress"}]});
    device.edit(|state| state.tasks = vec![other]);
    assert!(tidy().is_some());
    assert_eq!(own_files(&device), 2);

    device.edit(|state| state.tasks.clear());
    assert!(tidy().is_some());
    assert_eq!(own_files(&device), 0);
}

/// The files after a deployment that the device refused, as `name: state`.
fn tidied(device: &Device) -> Vec<String> {
    let unit = unit(device, action_with_files());
    device.edit(|state| {
        state.fault = Fault::Result(422, "declaration failed", "01070151:3: refused");
    });
    let (outcome, receipts) = submit(device, &unit);
    assert!(matches!(outcome, Outcome::Refused { .. }), "{outcome:?}");
    let receipts = receipts.0.into_inner().unwrap();
    let last = receipts.last().unwrap();
    let after = codec(device).tidy(&Call::new(), &unit, "attempt-1", last, &outcome);
    let after = after.unwrap();
    assert_eq!(Receipt::from_json(&after.to_json()).as_ref(), Some(&after));
    // A recovery does not do it again.
    let again = codec(device).tidy(&Call::new(), &unit, "attempt-1", &after, &outcome);
    assert_eq!(again, None);
    let Receipt::As3 { files, .. } = after else {
        panic!("{after:?}");
    };
    let text = |one: &TemporaryFile| {
        let name = one.path.strip_prefix("/var/config/rest/downloads/");
        let state = match one.state {
            FileState::Removed => "removed".into(),
            FileState::Left(reason) => json!(reason).as_str().unwrap().to_owned(),
        };
        format!("{}: {state}", name.unwrap())
    };
    files.iter().map(text).collect()
}

#[test]
fn only_the_files_of_this_deployment_are_removed() {
    let device = Device::default();
    let other = ["_Other_A1_ca", "appsvcs_update.cli", "_Shop_A1_probe"];
    device.edit(|state| state.files = other.map(str::to_owned).into());
    assert_eq!(
        tidied(&device),
        [
            "_Shop_A1_ca: removed",
            "_Shop_A1_probe: was-there-before",
            "waf.xml: no-tenant-in-name",
        ]
    );
    device.edit(|state| {
        let left: Vec<_> = state.files.iter().map(String::as_str).collect();
        let expected = [
            "_Other_A1_ca",
            "_Shop_A1_probe",
            "appsvcs_update.cli",
            "waf.xml",
        ];
        assert_eq!(left, expected);
    });
}

#[test]
fn a_file_stays_if_another_request_can_use_it_or_nothing_shows_the_folder() {
    let device = Device::default();
    device.edit(|state| state.other_request = true);
    let expected = [
        "_Shop_A1_ca: other-request",
        "_Shop_A1_probe: other-request",
        "waf.xml: no-tenant-in-name",
    ];
    assert_eq!(tidied(&device), expected);

    let device = Device::default();
    device.edit(|state| state.has_no_shell = true);
    let expected = [
        "_Shop_A1_ca: no-access",
        "_Shop_A1_probe: no-access",
        "waf: no-access",
    ];
    assert_eq!(tidied(&device), expected);
}

#[test]
fn nothing_is_removed_while_the_run_is_in_doubt() {
    let device = Device::default();
    let unit = unit(&device, action_with_files());
    device.edit(|state| state.fault = Fault::LostReply);
    let (outcome, receipts) = submit(&device, &unit);
    let last = receipts.0.lock().unwrap().last().unwrap().clone();
    let tidy = |outcome| codec(&device).tidy(&Call::new(), &unit, "attempt-1", &last, outcome);
    assert_eq!(tidy(&outcome), None);
    device.edit(|state| assert_eq!(state.files.len(), 3));
    let outcome = recover(&device, &unit, &receipts);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    assert!(tidy(&outcome).is_some());
    device.edit(|state| assert_eq!(state.files.len(), 1));
}

#[test]
fn a_changed_unit_is_not_sent() {
    let device = Device::default();
    let mut unit = unit(&device, action(80, false));
    if let Some(Step::Rest { body, .. }) = unit.steps.first_mut() {
        body["persist"] = true.into();
    }
    let (outcome, _) = submit(&device, &unit);
    assert!(matches!(
        outcome,
        Outcome::NotCommitted {
            proof: Proof::NotSent,
            ..
        }
    ));
    device.edit(|state| assert_eq!(state.deployments.len(), 0));
}

/// AS3 can lose a call of its own in the middle of a deployment.
#[test]
fn a_failure_in_the_middle_is_in_doubt_until_a_comparison_and_is_not_sent_again() {
    for (code, response) in [(429, "Too Many Requests"), (422, "socket hang up")] {
        let device = Device::default();
        let unit = unit(&device, action(80, false));
        device.edit(|state| state.fault = Fault::Result(code, "declaration failed", response));
        let (outcome, receipts) = submit(&device, &unit);
        assert_eq!(cause(outcome).code, "bigip.commit.unknown");

        // The device has only a part.
        device.edit(|state| state.device = Some(json!({"A1": {}})));
        assert_eq!(
            cause(recover(&device, &unit, &receipts)).code,
            "bigip.commit.unknown"
        );
        device.edit(|state| state.device = state.stored.clone());
        let outcome = recover(&device, &unit, &receipts);
        assert!(matches!(outcome, Outcome::Satisfied { .. }), "{outcome:?}");
        device.edit(|state| assert_eq!(state.deployments.len(), 1));
    }
}

/// An application of FAST, for a tenant that another one is in.
fn of_fast(port: u16) -> Action {
    let Action::Deploy(mut declaration) = action(port, true) else {
        unreachable!();
    };
    declaration[TENANT]["A1"]["constants"] =
        json!({"class": "Constants", "fast": {"template": "own/one"}});
    Action::Application {
        name: "A1".into(),
        declaration: Some(declaration),
    }
}

#[test]
fn one_application_goes_with_the_others_as_the_device_has_them() {
    let device = deployed(false);
    let encrypted = json!({"class": "Application", "probe": {
        "class": "Monitor", "monitorType": "http",
        "passphrase": {"ciphertext": "JE0kMQ==", "protected": "ZjVzdg=="},
    }});
    device.edit(|state| {
        for tenant in [&mut state.stored, &mut state.device] {
            let tenant = tenant.as_mut().unwrap();
            tenant["mail"] = encrypted.clone();
            tenant["A1"]["constants"] = json!({"class": "Constants", "fast": {}});
        }
    });
    let unit = unit(&device, of_fast(81));
    assert!(unit.needs[0].operation.starts_with("deploy-application@"));
    let shown = unit.to_json().to_string();
    assert!(!shown.contains("JE0kMQ=="), "the plan has no other secret");
    assert!(is_protected(&unit));

    let (outcome, receipts) = submit(&device, &unit);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    device.edit(|state| {
        let sent = &state.deployments.last().unwrap()["declaration"][TENANT];
        assert_eq!(sent["mail"], encrypted);
        assert_eq!(sent["A1"]["web"]["members"][0]["servicePort"], 81);
        assert!(sent["A1"]["mon"]["passphrase"]["ciphertext"].is_string());
        assert!(sent["A1"]["constants"]["fast"]["lastModified"].is_string());
    });

    // After a lost task, the comparison has the others too.
    device.edit(|state| state.tasks.clear());
    let outcome = recover(&device, &unit, &receipts);
    assert!(matches!(outcome, Outcome::Satisfied { .. }), "{outcome:?}");
}

#[test]
fn the_last_application_shows_no_difference() {
    let device = deployed(false);
    let last = Action::Application {
        name: "A1".into(),
        declaration: None,
    };
    let key = model::key(TENANT).unwrap();
    device.edit(|state| state.dry_runs = 0);
    let review = codec(&device)
        .as3_review(&Call::new(), &key, &last)
        .unwrap();
    assert_eq!(review.changes, vec![]);
    device.edit(|state| assert_eq!(state.dry_runs, 1, "only the stored declaration"));
}

#[test]
fn another_change_of_the_tenant_stops_an_application() {
    let device = deployed(false);
    device.edit(|state| {
        let stored = state.stored.as_mut().unwrap();
        stored["A1"]["constants"] = json!({"class": "Constants", "fast": {}});
    });
    let unit = unit(&device, of_fast(81));
    device.edit(|state| state.key += 1);
    let (outcome, _) = submit(&device, &unit);
    let Outcome::NotCommitted { proof, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(proof, Proof::Stale);
    device.edit(|state| assert_eq!(state.deployments.len(), 1));
}

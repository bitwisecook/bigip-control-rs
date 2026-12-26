// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The preview and the undo of one AS3 tenant, and of one application of FAST.
//! The public catalogue stops each deployment before its request. The private
//! fixture catalogue permits synthetic deployments and their inverses.

#[path = "unproven/mod.rs"]
mod unproven;

use std::sync::{Arc, Mutex};

use bigip_adaptor::port::{as3_readback_digest, as3_readback_matches, baseline_digest};
use bigip_control::application::as3::{Declaration, Effect};
use bigip_control::application::fast::deployment::{RenderRequest, Rendered};
use bigip_control::blocking::{Adaptor, Device, Providers, Transaction};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, ObjectRef, Problem, Read};
use bigip_execution::{MemoryStore, RunRecord, Store};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

const OWN: &str = "/mgmt/shared/appsvcs/declare/Shop";

/// The replies have the form that AS3 3.56.0 gives on 21.1.0.4.
#[derive(Default)]
struct State {
    /// The tenant that AS3 has, on the device and in its stored declaration.
    tenant: Option<Json>,
    // An independent AS3 writer can change the ADC envelope without changing Shop.
    other: Option<Json>,
    archive_timestamp: u32,
    schema_version: Option<&'static str>,
    key: u32,
    by_hand: bool,
    dry_runs: u32,
    /// Whether AS3 was never on the device.
    without_as3: bool,
    /// The status and the text of a refusal in place of the tenant.
    refusal: Option<(u16, &'static str)>,
    folder_reads: u32,
    writes: Vec<Json>,
    tasks: Vec<Json>,
}

impl State {
    /// Both named GETs carry the same envelope, but only their own tenant.
    fn tenant_reply(&self, name: &str) -> (u16, Json) {
        let (tenant, lock) = match name {
            "Shop" => (&self.tenant, format!("key-{}", self.key)),
            "Other" => (&self.other, "other-key".into()),
            _ => panic!("unknown fixture tenant {name}"),
        };
        let Some(mut tenant) = tenant.clone() else {
            return (
                404,
                json!({"code": 404, "message": "declaration in specified path not found"}),
            );
        };
        tenant["optimisticLockKey"] = lock.into();
        // Each comparison writes its ID to the stored declaration.
        let id = format!("run-{}-{}", self.dry_runs, self.archive_timestamp);
        (
            200,
            json!({"class": "ADC", "id": id,
            "controls": {"class": "Controls", "archiveTimestamp": self.archive_timestamp},
            "schemaVersion": self.schema_version.unwrap_or("3.50.0"), (name): tenant}),
        )
    }

    fn dry_run(&mut self, body: &Json) -> Json {
        assert_eq!(body["action"], "dry-run");
        self.dry_runs += 1;
        let entry = |kind: &str, name: &str, command: &str| json!({"kind": kind, "path": [format!("/Shop/A1/{name}")], "command": command});
        let mut difference = vec![];
        match &self.tenant {
            None => difference.push(entry("N", "web", "ltm pool")),
            Some(now) if now["A1"] != body["declaration"]["Shop"]["A1"] => difference.push(json!({
                "kind": "E", "path": ["/Shop/A1/web", "properties", "members"], "command": "ltm pool",
            })),
            Some(_) => {}
        }
        if self.by_hand {
            difference.push(entry("D", "by_hand", "ltm rule"));
        }
        let message = if difference.is_empty() {
            "no change"
        } else {
            "success"
        };
        json!({
            "results": [{"code": 200, "message": message, "dryRun": true, "tenant": "Shop"}],
            "traces": {"ShopDiff": difference},
        })
    }

    /// Executes one task and records the exact body. A first deployment and
    /// its named removal must take the same path through the adaptor.
    fn submit(&mut self, body: Json) -> Json {
        assert_eq!(body["action"], "deploy", "never remove all tenants");
        assert_eq!(body["persist"], false);
        let declaration = &body["declaration"];
        assert_eq!(declaration["updateMode"], "selective");
        let tenants: Vec<_> = declaration
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, block)| block["class"] == "Tenant")
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(tenants, ["Shop"]);
        let mut tenant = declaration["Shop"].clone();
        let lock = tenant.as_object_mut().unwrap().remove("optimisticLockKey");
        if self.tenant.is_some() {
            assert_eq!(lock, Some(json!(format!("key-{}", self.key))));
        } else {
            assert_eq!(lock, None);
        }
        self.tenant = (!tenant["A1"].is_null()).then_some(tenant);
        self.key += 1;
        let id = format!("task-{}", self.writes.len() + 1);
        let result = json!({"code": 200, "message": "success", "tenant": "Shop", "declarationId": declaration["id"]});
        self.tasks.push(json!({"id": id, "results": [result]}));
        self.writes.push(body);
        json!({"id": id, "results": [{"code": 0, "message": "Declaration successfully submitted"}]})
    }
}

#[derive(Clone, Default)]
struct Exchange(Arc<Mutex<State>>);

impl Exchange {
    fn edit(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.0.lock().unwrap());
    }

    /// Another program deploys and removes a different tenant, as in trace 61.
    fn deploy_other(&self) {
        self.edit(|state| {
            state.other = Some(json!({"class": "Tenant", "A2": {"class": "Application"}}));
            state.archive_timestamp += 1;
        });
    }

    fn remove_other(&self) {
        self.edit(|state| {
            assert!(state.other.take().is_some());
            state.archive_timestamp += 1;
            state.schema_version = Some("3.56.0");
        });
    }

    /// Another program deploys the tenant with this port.
    fn deploy(&self, port: u16) {
        self.edit(|state| {
            state.tenant = Some(declaration(port).into_json()["Shop"].clone());
            state.key += 1;
        });
    }
}

impl HttpExchange for Exchange {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let mut state = self.0.lock().unwrap();
        let missing = |text: &str| (404, json!({"code": 404, "message": text}));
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
            ("GET", "/mgmt/shared/appsvcs/info") => (
                200,
                json!({"version": "3.56.0", "release": "10", "schemaCurrent": "3.56.0", "schemaMinimum": "3.0.0"}),
            ),
            ("GET", "/mgmt/tm/auth/partition?$select=name") => {
                let mut items = vec![json!({"name": "Common"})];
                if state.other.is_some() {
                    items.push(json!({"name": "Other"}));
                }
                if state.tenant.is_some() {
                    items.push(json!({"name": "Shop"}));
                }
                (200, json!({"items": items}))
            }
            ("GET", "/mgmt/tm/auth/partition/Other") => match &state.other {
                Some(_) => (200, json!({"name": "Other"})),
                None => missing("01020036:3: The requested folder (/Other) was not found."),
            },
            ("GET", "/mgmt/tm/auth/partition/Shop") => match &state.tenant {
                Some(_) => (200, json!({"name": "Shop"})),
                None => missing("01020036:3: The requested folder (/Shop) was not found."),
            },
            ("GET", path) if path.starts_with("/mgmt/tm/sys/folder/~Common~appsvcs") => {
                state.folder_reads += 1;
                if state.without_as3 {
                    missing("01020036:3: The requested folder (/Common/appsvcs) was not found.")
                } else {
                    (
                        200,
                        json!({"name": "appsvcs", "partition": "Common", "fullPath": "/Common/appsvcs"}),
                    )
                }
            }
            ("GET", path) if path.starts_with("/mgmt/tm/sys/folder/~Shop") => {
                (200, json!({"name": "Shop", "fullPath": "/Shop"}))
            }
            ("GET", path) if path.starts_with("/mgmt/tm/ltm/pool/") => {
                missing("01020036:3: The requested Pool (/Shop/other) was not found.")
            }
            ("GET", path) if path.starts_with(OWN) && state.refusal.is_some() => {
                let (code, message) = state.refusal.unwrap();
                (code, json!({"code": code, "message": message}))
            }
            ("GET", path) if path == format!("{OWN}?showHash=true") => state.tenant_reply("Shop"),
            ("GET", "/mgmt/shared/appsvcs/declare/Other?showHash=true") => {
                state.tenant_reply("Other")
            }
            ("GET", "/mgmt/shared/fast/templates/own/pool") => (
                200,
                json!({"title": "pool", "_parametersSchema": {"properties": {}}}),
            ),
            ("POST", "/mgmt/shared/fast/render") => {
                let body: Json = serde_json::from_slice(&request.body).unwrap();
                let port = &body[0]["parameters"]["port"];
                let pool = json!({"class": "Pool", "members": [
                    {"servicePort": port, "serverAddresses": ["192.0.2.11"]}]});
                (
                    200,
                    json!({"code": 200, "message": [{
                        "appDef": {"class": "ADC", "schemaVersion": "3.0.0", "Shop": {
                            "class": "Tenant", "A1": {"class": "Application", "web": pool}}},
                        "metaData": {"template": "own/pool", "view": body[0]["parameters"],
                            "lastModified": "2026-12-24T00:00:00.000Z", "ipamAddrs": {}},
                    }]}),
                )
            }
            ("GET", "/mgmt/shared/appsvcs/task") => (200, json!({"items": state.tasks})),
            ("GET", path) if path.starts_with("/mgmt/shared/appsvcs/task/") => {
                let id = path.rsplit('/').next().unwrap();
                let task = state.tasks.iter().find(|task| task["id"] == id).unwrap();
                (200, task.clone())
            }
            ("POST", path) if path == format!("{OWN}?async=true") => {
                let body: Json = serde_json::from_slice(&request.body).unwrap();
                (202, state.submit(body))
            }
            ("POST", OWN) => {
                let body = serde_json::from_slice(&request.body).unwrap();
                (200, state.dry_run(&body))
            }
            (method, path) => panic!("{method} {path}"),
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

fn declaration(port: u16) -> Declaration {
    Declaration::from_json(json!({
        "class": "ADC", "schemaVersion": "3.50.0",
        "Shop": {"class": "Tenant", "A1": {
            "class": "Application",
            "web": {"class": "Pool", "members": [
                {"servicePort": port, "serverAddresses": ["192.0.2.11"]}]},
        }},
    }))
    .unwrap()
}

fn open(exchange: &Exchange, store: &Arc<MemoryStore>) -> Adaptor {
    let rest = RestDriver::new(Connection::exchange(exchange.clone()));
    let store: Arc<dyn Store> = store.clone();
    Adaptor::open([("edge", rest)], Providers::store(store)).unwrap()
}

fn device(exchange: &Exchange) -> Device {
    open(exchange, &Arc::default()).device("edge").unwrap()
}

fn deploy(device: &Device, port: u16) -> Transaction {
    let request = Some("shop-1");
    device
        .as3_workload(&declaration(port), "Shop", "payments", request)
        .unwrap()
}

#[test]
fn a_deployment_needs_a_comparison_and_then_names_each_object() {
    let exchange = Exchange::default();
    exchange.deploy(80);
    exchange.edit(|state| state.by_hand = true);
    let call = Call::new();
    let mut tx = deploy(&device(&exchange), 81);
    tx.load(&call).unwrap();
    exchange.edit(|state| assert_eq!(state.dry_runs, 0, "a read starts no comparison"));
    let blocked = tx.preview().blockers;
    assert_eq!(blocked[0].code, "bigip.preview.incomplete-baseline");

    tx.compare(&call).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    let native = &preview.units[0].native;
    assert!(native.contains("effect: change ltm pool /Shop/A1/web (members)"));
    assert!(native.contains("effect: delete ltm rule /Shop/A1/by_hand"));
    assert_eq!(preview.irreversible.len(), 1, "no undo of a change by hand");
    let [warning] = preview.warnings.as_slice() else {
        panic!("{:?}", preview.warnings);
    };
    assert_eq!(warning.code, "bigip.preview.as3");
    let review = &tx.tenant_reviews()["Shop"];
    assert_eq!(review.version, "3.56.0-10");
    assert_eq!(review.drift[0].effect, Effect::Delete);

    // The lab has no record of a deployment by this version of AS3.
    let refused = tx.qualify(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.qualify.capability");
    assert!(refused.problem().message.contains("deploy@3.56.0-10"));
}

#[test]
fn a_tenant_that_is_as_declared_needs_no_request() {
    let exchange = Exchange::default();
    exchange.deploy(80);
    let mut tx = deploy(&device(&exchange), 80);
    tx.compare(&Call::new()).unwrap();
    let preview = tx.preview();
    assert_eq!((preview.blockers.len(), preview.units.len()), (0, 0));
}

#[test]
fn a_request_with_a_wrong_name_or_no_owner_is_an_error() {
    let device = device(&Exchange::default());
    let code = |result: Result<Transaction, bigip_control::Error>| {
        result.map(drop).unwrap_err().problem().code.clone()
    };
    let document = declaration(80);
    for (tenant, owner) in [("Other", "payments"), ("Shop", " ")] {
        let made = device.as3_workload(&document, tenant, owner, None);
        assert_eq!(code(made), "bigip.preview.path");
    }
    for tenant in ["Common", "a/b", ""] {
        let made = device.as3_retirement(tenant, "payments", None);
        assert_eq!(code(made), "bigip.preview.path");
    }
}

/// Puts a run that deployed the tenant in the journal.
fn committed(device: &Device, store: &MemoryStore, tx: &Transaction) {
    let key = ObjectRef::new("sys/as3-tenant", "/Shop");
    let view = device.load(&Call::new(), Read::key(key.clone())).unwrap();
    let readback = baseline_digest(view.observation(&key).unwrap());
    let preview = tx.preview();
    let unit = preview.units_for_execution()[0].to_json();
    let record: RunRecord = serde_json::from_value(json!({
        "id": "run-shop", "request_id": "shop-1", "authority": "edge",
        "owner": "payments", "digest": preview.digest(), "edits": tx.stored()["edits"],
        "units": [unit], "attempts": [], "state": "committed", "cause": null,
        "winner": "a", "committed_at": 1, "released": false, "readback": readback,
    }))
    .unwrap();
    assert!(store.create_run(&record).unwrap());
}

#[test]
fn an_undo_compares_the_tenant_again_and_stops_at_a_later_change() {
    let exchange = Exchange::default();
    exchange.deploy(80);
    let store = Arc::new(MemoryStore::default());
    let adaptor = open(&exchange, &store);
    let call = Call::new();
    let device = adaptor.device("edge").unwrap();
    let mut tx = deploy(&device, 81);
    tx.compare(&call).unwrap();
    exchange.deploy(81);
    committed(&device, &store, &tx);
    let outcome = adaptor.run("run-shop").unwrap().outcome(&call).unwrap();

    // The undo is complete, and needs only the lab record.
    let refused = outcome.revert(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.qualify.capability");
    assert!(refused.problem().message.contains("restore@3.56.0-10"));

    exchange.deploy(82);
    let refused = outcome.revert(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.preview.changed");
}

/// Needs the private AS3 fixture catalogue; the public catalogue must refuse these writes.
#[test]
#[ignore = "requires BIGIP_PRIVATE_CATALOGUE=fixtures/overlays/as3"]
fn the_first_deployment_can_be_reverted() {
    let exchange = Exchange::default();
    let store = Arc::new(MemoryStore::default());
    let adaptor = open(&exchange, &store);
    let call = Call::new();
    let device = adaptor.device("edge").unwrap();
    let mut tx = deploy(&device, 80);
    tx.compare(&call).unwrap();
    let committed = tx.commit(&call).unwrap();
    assert!(committed.is_committed());
    let record = store.get(committed.run().id()).unwrap().unwrap();
    let key = ObjectRef::new("sys/as3-tenant", "/Shop");
    let view = device.load(&call, Read::key(key.clone())).unwrap();
    let readback = as3_readback_digest(view.observation(&key).unwrap());
    assert_eq!(record.readback, readback);
    assert!(readback.is_some());
    let outcome = committed.revert(&call).unwrap();
    assert!(outcome.is_committed());
    exchange.edit(|state| {
        assert_eq!(state.writes.len(), 2);
        assert!(state.tenant.is_none());
        assert_eq!(state.writes[1]["declaration"]["Shop"]["class"], "Tenant");
        assert!(state.writes[1]["declaration"]["Shop"]["A1"].is_null());
    });
}

/// WB-134, trace 61: another tenant changes only the ADC envelope of Shop.
/// The first deployment still owns Shop and its inverse must name Shop alone.
#[test]
#[ignore = "requires BIGIP_PRIVATE_CATALOGUE=fixtures/overlays/as3"]
fn unrelated_deploy_and_removal_do_not_block_the_first_inverse() {
    for remove_other in [false, true] {
        let exchange = Exchange::default();
        let store = Arc::new(MemoryStore::default());
        let adaptor = open(&exchange, &store);
        let call = Call::new();
        let device = adaptor.device("edge").unwrap();
        let key = ObjectRef::new("sys/as3-tenant", "/Shop");
        let mut tx = deploy(&device, 80);
        tx.compare(&call).unwrap();
        let committed = tx.commit(&call).unwrap();
        assert!(committed.is_committed());
        let before = device.load(&call, Read::key(key.clone())).unwrap();
        exchange.deploy_other();
        if remove_other {
            exchange.remove_other();
        }
        let after = device.load(&call, Read::key(key.clone())).unwrap();
        let before = before.observation(&key).unwrap();
        let after = after.observation(&key).unwrap();
        assert_ne!(baseline_digest(before), baseline_digest(after));
        let proof = as3_readback_digest(before).unwrap();
        assert_eq!(as3_readback_digest(after).as_deref(), Some(proof.as_str()));
        assert!(!as3_readback_matches(after, &baseline_digest(before)));
        let before = bigip_planner::as3::stored(before).unwrap();
        let after = bigip_planner::as3::stored(after).unwrap();
        assert_eq!(before.lock_key, after.lock_key);
        assert_eq!(before.partition, after.partition);
        let mut expected = before.declaration.unwrap();
        let actual = after.declaration.unwrap();
        assert_eq!(expected["Shop"], actual["Shop"]);
        assert_ne!(
            expected["controls"]["archiveTimestamp"],
            actual["controls"]["archiveTimestamp"]
        );
        assert_eq!(
            expected["schemaVersion"] != actual["schemaVersion"],
            remove_other
        );
        // The reader already removes the root request ID. Nothing else differs.
        expected["controls"]["archiveTimestamp"] = actual["controls"]["archiveTimestamp"].clone();
        expected["schemaVersion"] = actual["schemaVersion"].clone();
        assert_eq!(expected, actual);
        let other = exchange.0.lock().unwrap().other.clone();
        assert_eq!(other.is_none(), remove_other);
        let other_key = ObjectRef::new("sys/as3-tenant", "/Other");
        let other_before = device.load(&call, Read::key(other_key.clone())).unwrap();
        let other_before =
            as3_readback_digest(other_before.observation(&other_key).unwrap()).unwrap();
        assert!(committed.revert(&call).unwrap().is_committed());
        let other_after = device.load(&call, Read::key(other_key.clone())).unwrap();
        assert!(as3_readback_matches(
            other_after.observation(&other_key).unwrap(),
            &other_before
        ));
        exchange.edit(|state| {
            assert_eq!(state.writes.len(), 2);
            assert!(state.tenant.is_none());
            assert_eq!(state.other, other);
            assert_eq!(state.writes[1]["declaration"]["Shop"]["class"], "Tenant");
            assert!(state.writes[1]["declaration"]["Shop"]["A1"].is_null());
        });
    }
}

/// A confirmed task is not a licence to delete a later declaration, or to
/// guess the declaration that a run left when its readback was unavailable.
#[test]
#[ignore = "requires BIGIP_PRIVATE_CATALOGUE=fixtures/overlays/as3"]
fn the_first_deployment_needs_its_readback_to_revert() {
    let exchange = Exchange::default();
    let store = Arc::new(MemoryStore::default());
    let adaptor = open(&exchange, &store);
    let call = Call::new();
    let device = adaptor.device("edge").unwrap();
    let mut tx = deploy(&device, 80);
    tx.compare(&call).unwrap();
    let committed = tx.commit(&call).unwrap();
    assert!(committed.is_committed());
    let mut record = store.get(committed.run().id()).unwrap().unwrap();
    let original = record.readback.take().unwrap();
    store.put(&record).unwrap();
    let dry_runs = exchange.0.lock().unwrap().dry_runs;
    let refused = committed.revert(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.preview.changed");
    assert!(refused.problem().message.contains("no readback digest"));
    exchange.edit(|state| {
        assert_eq!(state.writes.len(), 1);
        assert_eq!(state.dry_runs, dry_runs, "no comparison without proof");
    });

    record.readback = Some("as3-tenant-v9:unknown".into());
    store.put(&record).unwrap();
    assert_eq!(
        committed.revert(&call).unwrap_err().problem().code,
        "bigip.preview.changed"
    );
    exchange.edit(|state| assert_eq!(state.writes.len(), 1));

    record.readback = Some(original);
    store.put(&record).unwrap();
    exchange.deploy(81);
    let refused = committed.revert(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.preview.changed");
    assert!(
        refused
            .problem()
            .message
            .contains("differs from the run's readback")
    );
    exchange.edit(|state| assert_eq!(state.writes.len(), 1));
}

/// A legacy receipt can prove the exact old observation, but cannot prove a
/// projected observation when the ADC envelope has changed in the meantime.
#[test]
#[ignore = "requires BIGIP_PRIVATE_CATALOGUE=fixtures/overlays/as3"]
fn old_readback_can_prove_only_the_same_complete_state() {
    for change_envelope in [false, true] {
        let exchange = Exchange::default();
        let store = Arc::new(MemoryStore::default());
        let adaptor = open(&exchange, &store);
        let call = Call::new();
        let device = adaptor.device("edge").unwrap();
        let mut tx = deploy(&device, 80);
        tx.compare(&call).unwrap();
        let committed = tx.commit(&call).unwrap();
        let mut record = store.get(committed.run().id()).unwrap().unwrap();
        let key = ObjectRef::new("sys/as3-tenant", "/Shop");
        let view = device.load(&call, Read::key(key.clone())).unwrap();
        record.readback = Some(baseline_digest(view.observation(&key).unwrap()));
        store.put(&record).unwrap();
        if change_envelope {
            exchange.deploy_other();
            assert_eq!(
                committed.revert(&call).unwrap_err().problem().code,
                "bigip.preview.changed"
            );
        } else {
            assert!(committed.revert(&call).unwrap().is_committed());
        }
        exchange.edit(|state| {
            assert_eq!(state.writes.len(), if change_envelope { 1 } else { 2 });
            assert_eq!(state.tenant.is_some(), change_envelope);
        });
    }
}

/// Even if the lock key stays the same, content of the target is evidence.
/// The envelope exceptions do not apply to the same names within the tenant.
#[test]
#[ignore = "requires BIGIP_PRIVATE_CATALOGUE=fixtures/overlays/as3"]
fn unrelated_deployment_does_not_hide_target_drift() {
    for (field, value) in [
        ("id", json!("target-id")),
        ("schemaVersion", json!("target-version")),
        ("controls", json!({"archiveTimestamp": "target-timestamp"})),
        ("label", json!("different target label")),
    ] {
        let exchange = Exchange::default();
        let store = Arc::new(MemoryStore::default());
        let adaptor = open(&exchange, &store);
        let call = Call::new();
        let device = adaptor.device("edge").unwrap();
        let mut tx = deploy(&device, 80);
        tx.compare(&call).unwrap();
        let committed = tx.commit(&call).unwrap();
        exchange.deploy_other();
        exchange.edit(|state| state.tenant.as_mut().unwrap()[field] = value);
        assert_eq!(
            committed.revert(&call).unwrap_err().problem().code,
            "bigip.preview.changed",
            "{field}"
        );
        exchange.edit(|state| {
            assert_eq!(state.writes.len(), 1);
            assert!(state.tenant.is_some());
            assert!(state.other.is_some());
        });
    }
}

/// A matching declaration does not override the native dry-run evidence.
#[test]
#[ignore = "requires BIGIP_PRIVATE_CATALOGUE=fixtures/overlays/as3"]
fn unrelated_deployment_does_not_hide_native_drift() {
    let exchange = Exchange::default();
    let store = Arc::new(MemoryStore::default());
    let adaptor = open(&exchange, &store);
    let call = Call::new();
    let device = adaptor.device("edge").unwrap();
    let mut tx = deploy(&device, 80);
    tx.compare(&call).unwrap();
    let committed = tx.commit(&call).unwrap();
    exchange.deploy_other();
    exchange.edit(|state| state.by_hand = true);
    let refused = committed.revert(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.qualify.irreversible");
    exchange.edit(|state| {
        assert_eq!(state.writes.len(), 1);
        assert!(state.tenant.is_some());
        assert!(state.other.is_some());
    });
}

/// A missing or unread declaration cannot acquire proof by hashing what the
/// reader does have. Neither old nor new receipts make such a read complete.
#[test]
fn incomplete_as3_readback_cannot_prove_an_inverse() {
    use bigip_object::{FieldState, Presence, UnreadReason, Value};
    let exchange = Exchange::default();
    exchange.deploy(80);
    let device = device(&exchange);
    let key = ObjectRef::new("sys/as3-tenant", "/Shop");
    let view = device.load(&Call::new(), Read::key(key.clone())).unwrap();
    let complete = view.observation(&key).unwrap();
    let proof = as3_readback_digest(complete).unwrap();
    let legacy = baseline_digest(complete);
    let mut unread = complete.clone();
    unread.presence = Presence::Unknown(UnreadReason::NotRequested);
    let mut redacted = complete.clone();
    let mut stored = bigip_planner::as3::stored(complete).unwrap();
    stored.declaration = None;
    redacted.fields.insert(
        bigip_planner::as3::STATE.into(),
        FieldState::explicit(Value::Text(serde_json::to_string(&stored).unwrap().into())),
    );
    let mut partition_only = redacted.clone();
    stored.lock_key = None;
    partition_only.fields.insert(
        bigip_planner::as3::STATE.into(),
        FieldState::explicit(Value::Text(serde_json::to_string(&stored).unwrap().into())),
    );
    for incomplete in [unread, redacted, partition_only] {
        assert_eq!(as3_readback_digest(&incomplete), None);
        assert!(!as3_readback_matches(&incomplete, &proof));
        assert!(!as3_readback_matches(&incomplete, &legacy));
        assert!(!as3_readback_matches(
            &incomplete,
            &baseline_digest(&incomplete)
        ));
    }
}

#[test]
fn a_native_change_stops_in_a_partition_that_as3_has() {
    let exchange = Exchange::default();
    let device = device(&exchange);
    let found = |name: &str| {
        let mut tx = device.transaction(None);
        tx.push(bigip_planner::Edit::Add {
            key: ObjectRef::new("ltm/pool", name),
            fields: std::collections::BTreeMap::default(),
        });
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        let ours = |all: Vec<Problem>| {
            let ours = all.into_iter().filter(|one| one.message.contains("AS3"));
            ours.map(|one| one.code).collect::<Vec<_>>()
        };
        (ours(preview.blockers), ours(preview.warnings))
    };
    let nothing = (vec![], vec![]);
    let blocker = |code: &str| (vec![code.to_owned()], vec![]);
    assert_eq!(found("/Shop/other"), nothing, "AS3 does not have it");
    exchange.deploy(80);
    assert_eq!(found("/Shop/other"), blocker("bigip.ownership.other"));

    // Nothing can ask AS3, and a repeat gives the same.
    let unchecked = (vec![], vec!["bigip.preview.as3-unchecked".to_owned()]);
    for refusal in [
        (401, "Authorization failed"),
        (403, "Forbidden"),
        (404, "Public URI path not registered"),
    ] {
        exchange.edit(|state| state.refusal = Some(refusal));
        assert_eq!(found("/Shop/other"), unchecked, "{refusal:?}");
    }
    // A repeat can give the answer.
    exchange.edit(|state| state.refusal = Some((503, "busy")));
    let again = blocker("bigip.preview.incomplete-baseline");
    assert_eq!(found("/Shop/other"), again);

    exchange.edit(|state| (state.without_as3, state.folder_reads) = (true, 0));
    assert_eq!(found("/Common/other"), nothing);
    exchange.edit(|state| assert_eq!(state.folder_reads, 0));
    for _ in 0..3 {
        assert_eq!(found("/Shop/other"), nothing);
    }
    exchange.edit(|state| assert_eq!(state.folder_reads, 1, "one read for all plans"));
}

fn rendered(device: &Device, port: u16) -> Rendered {
    let definition = json!({"name": "own/pool", "parameters": {"port": port}});
    let request = RenderRequest::from_json(definition).unwrap();
    device.fast_render(&Call::new(), &request).unwrap()
}

#[test]
fn an_application_of_fast_goes_through_the_comparison_of_as3() {
    let exchange = Exchange::default();
    let device = device(&exchange);
    let first = rendered(&device, 80);
    assert_eq!((first.tenant(), first.application()), ("Shop", "A1"));
    let call = Call::new();
    let shop = first.declaration()["Shop"].clone();
    exchange.edit(|state| {
        let mut shop = shop;
        shop["other"] = json!({"class": "Application"});
        (state.tenant, state.key) = (Some(shop), 1);
    });

    let mut tx = device
        .fast_workload(&rendered(&device, 81), "payments", None)
        .unwrap();
    tx.compare(&call).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    let native = &preview.units[0].native;
    assert!(native.contains("each other application of the tenant"));
    assert!(native.contains("effect: change ltm pool /Shop/A1/web (members)"));
    assert_eq!(preview.irreversible, vec![]);
    let refused = tx.qualify(&call).unwrap_err();
    assert!(
        refused
            .problem()
            .message
            .contains("deploy-application@3.56.0-10")
    );

    let code = |application: &str| {
        let made = device.fast_retirement("Shop", application, "payments", None);
        let mut tx = made.unwrap();
        tx.compare(&call).unwrap();
        tx.preview().blockers.first().map(|one| one.code.clone())
    };
    assert_eq!(code("A1").as_deref(), Some("bigip.qualify.capability"));
    let other = code("other");
    assert_eq!(other.as_deref(), Some("bigip.ownership.other"));
    assert_eq!(code("absent"), None);
    assert!(
        device
            .fast_retirement("Shop", "a/b", "payments", None)
            .is_err()
    );
}

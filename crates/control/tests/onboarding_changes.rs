// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The values of now and after for the objects that a DO document names.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_control::baseline::onboarding::{DocumentChanges, Effect, FieldChange, Unclear};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

const SECRET: &str = "fixture-secret";

/// The replies by the path without its query. Any other object is missing.
struct Replies(BTreeMap<&'static str, Json>);

impl HttpExchange for Replies {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        assert!(!request.path.contains(SECRET) && !request.path.contains("hidden"));
        let path = request.path.split('?').next().unwrap();
        let missing = json!({"code": 404, "message": "01020036:3: not found", "errorStack": []});
        let found = self.0.get(path);
        // A device without the module DNS has no such kind.
        let status = match found {
            Some(_) => 200,
            None if path.starts_with("/mgmt/tm/gtm/") => 400,
            None => 404,
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: serde_json::to_vec(found.unwrap_or(&missing)).unwrap(),
        })
    }
}

fn device(replies: impl IntoIterator<Item = (&'static str, Json)>) -> Device {
    let replies = Arc::new(Replies(replies.into_iter().collect()));
    let rest = RestDriver::new(Connection::exchange(replies));
    let adaptor = Adaptor::open([("edge", Driver::from(rest))], Providers::in_memory()).unwrap();
    adaptor.device("edge").unwrap()
}

fn changes(device: &Device, objects: &Json) -> DocumentChanges {
    let mut document = json!({"class": "Device", "schemaVersion": "1.9.0", "Common": objects});
    document["Common"]["class"] = json!("Tenant");
    device.onboarding_changes(&Call::new(), &document).unwrap()
}

fn at<'c>(changes: &'c DocumentChanges, path: &str) -> &'c FieldChange {
    let mut all = changes.fields.iter();
    let one = all.find(|one| one.paths.iter().any(|own| own == path));
    one.unwrap_or_else(|| panic!("{path} is not in {:#?}", changes.fields))
}

#[test]
fn each_field_has_the_value_of_now_and_after() {
    let device = device([
        (
            "/mgmt/tm/net/vlan/~Common~internal",
            json!({"kind": "tm:net:vlan:vlanstate", "name": "internal", "partition": "Common",
                "fullPath": "/Common/internal", "generation": 3, "mtu": 1500, "tag": 10,
                "failsafe": "disabled"}),
        ),
        (
            "/mgmt/tm/net/self/~Common~own",
            json!({"kind": "tm:net:self:selfstate", "name": "own", "partition": "Common",
                "fullPath": "/Common/own", "generation": 4, "address": "192.0.2.5/24",
                "vlan": "/Common/internal"}),
        ),
        (
            "/mgmt/tm/cli/global-settings",
            json!({"kind": "tm:cli:global-settings:global-settingsstate", "idleTimeout": "20"}),
        ),
    ]);
    let changes = changes(
        &device,
        &json!({
            "internal": {"class": "VLAN", "tag": 10, "mtu": 9000, "interfaces": [{"name": "1.1"}]},
            "own": {"class": "SelfIp", "address": "192.0.2.6/24", "vlan": "internal"},
            "new": {"class": "VLAN", "tag": 40, "interfaces": [{"name": "1.2"}]},
            "system": {"class": "System", "cliInactivityTimeout": 1200},
            "exit": {"class": "Route", "gw": "192.0.2.1", "localOnly": true},
            "east": {"class": "GSLBDataCenter", "location": "east"},
        }),
    );
    let mtu = at(&changes, "/Common/internal/mtu");
    assert_eq!(mtu.effect, Effect::Change);
    let value = |state: &Option<bigip_control::FieldState>| {
        state.as_ref().unwrap().value().unwrap().to_string()
    };
    assert_eq!(
        (value(&mtu.now), value(&mtu.after)),
        ("1500".into(), "9000".into())
    );
    let effect = |path| at(&changes, path).effect;
    assert_eq!(effect("/Common/internal/tag"), Effect::Same);
    assert_eq!(effect("/Common/own/address"), Effect::Change);
    // The document has `internal`, and the device `/Common/internal`.
    assert_eq!(effect("/Common/own/vlan"), Effect::Same);
    assert_eq!(effect("/Common/new/tag"), Effect::Create);
    // The document has seconds, and the device minutes.
    assert_eq!(effect("/Common/system/cliInactivityTimeout"), Effect::Same);
    let refused = Effect::Unclear(Unclear::NotRead);
    assert_eq!(effect("/Common/east/location"), refused);
    let unmapped = &changes.document.unmapped;
    assert_eq!(unmapped[0].path, "/Common/exit/localOnly");
}

#[test]
fn a_secret_is_not_in_the_result() {
    let device = device([(
        "/mgmt/tm/auth/user/one",
        json!({"kind": "tm:auth:user:userstate", "name": "one", "fullPath": "one",
            "generation": 1, "encryptedPassword": SECRET, "shell": "none"}),
    )]);
    let changes = changes(
        &device,
        &json!({
            "one": {"class": "User", "userType": "regular", "password": SECRET, "shell": "tmsh"},
            SECRET: {"class": "SnmpCommunity", "source": "all"},
            "licence": {"class": "License", "licenseType": "regKey", "regKey": SECRET},
        }),
    );
    let shown = format!("{changes:?}");
    assert!(!shown.contains(SECRET), "{shown}");
    assert_eq!(at(&changes, "/Common/one/password").effect, Effect::Secret);
    assert_eq!(at(&changes, "/Common/one/shell").effect, Effect::Change);
    assert_eq!(
        at(&changes, "/Common/hidden-1/source").effect,
        Effect::Secret
    );
    let mut unmapped = changes.document.unmapped.iter();
    assert!(unmapped.any(|one| one.class == "License" && one.path == "/Common/licence/regKey"));
}

#[test]
fn the_device_gives_its_own_name() {
    let own = json!({"kind": "tm:cm:device:devicestate", "name": "bigip1.example.test",
        "partition": "Common", "fullPath": "/Common/bigip1.example.test", "generation": 1,
        "selfDevice": "true", "configsyncIp": "192.0.2.5"});
    let device = device([
        (
            "/mgmt/tm/cm/device",
            json!({"kind": "tm:cm:device:devicecollectionstate", "items": [own.clone()]}),
        ),
        ("/mgmt/tm/cm/device/~Common~bigip1.example.test", own),
    ]);
    let changes = changes(
        &device,
        &json!({
            "own": {"class": "SelfIp", "address": "192.0.2.5/24", "vlan": "internal"},
            "sync": {"class": "ConfigSync", "configsyncIp": "/Common/own/address"},
        }),
    );
    let sync = at(&changes, "/Common/sync/configsyncIp");
    assert_eq!(sync.effect, Effect::Same);
}

#[test]
fn an_entry_that_only_the_device_has_is_shown() {
    let entries = json!([
        {"kind": "tm:net:routing:route-map:entries:entriesstate", "name": "10",
            "fullPath": "10", "action": "permit"},
        {"kind": "tm:net:routing:route-map:entries:entriesstate", "name": "20",
            "fullPath": "20", "action": "deny"},
    ]);
    let device = device([(
        "/mgmt/tm/net/routing/route-map/~Common~map",
        json!({"kind": "tm:net:routing:route-map:route-mapstate", "name": "map",
            "partition": "Common", "fullPath": "/Common/map", "generation": 1,
            "entriesReference": {"isSubcollection": true, "items": entries}}),
    )]);
    let changes = changes(
        &device,
        &json!({"map": {"class": "RouteMap", "entries": [{"name": 10, "action": "deny"}]}}),
    );
    let action = at(&changes, "/Common/map/entries/0/action");
    assert_eq!(action.effect, Effect::Change);
    let only: Vec<_> = changes
        .fields
        .iter()
        .filter(|one| one.effect == Effect::Extra)
        .collect();
    assert_eq!(only.len(), 1, "{:#?}", changes.fields);
    assert_eq!(only[0].key.as_ref().unwrap().name.as_deref(), Some("20"));
}

#[test]
fn a_value_in_another_text_is_not_clear() {
    let device = device([(
        "/mgmt/tm/sys/sshd",
        json!({"kind": "tm:sys:sshd:sshdstate", "include": "MaxAuthTries 6"}),
    )]);
    let changes = changes(
        &device,
        &json!({"ssh": {"class": "SSHD", "maxAuthTries": 3}}),
    );
    let tries = at(&changes, "/Common/ssh/maxAuthTries");
    assert_eq!(tries.effect, Effect::Unclear(Unclear::Packed));
    assert!(tries.now.is_some() && tries.after.is_none());
}

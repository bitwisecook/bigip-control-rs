// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The replies have the form of F5's public source, version 1.26.0, with
//! invented names. No device gave them.

use serde_json::{Value, json};

use super::*;

const TOKEN: &str = "probe-password";

fn definition() -> Value {
    json!({"name": "own/probe", "parameters": {
        "tenant_name": "Shop", "app_name": "web", "send": "GET /<a>",
        "monitor_passphrase": {"secret": TOKEN, "version": "1"},
    }})
}

/// What FAST gives for a body, with the password in this place of the template.
fn reply(request: &RenderRequest, monitor: impl Fn(&Value) -> Value) -> Value {
    let body = &request.body()[0];
    let parameters = &body["parameters"];
    let mut reply = json!({"code": 200, "message": [{
        "appDef": {"class": "ADC", "schemaVersion": "3.0.0", "Shop": {"class": "Tenant", "web": {
            "class": "Application",
            "check": monitor(&parameters["monitor_passphrase"]),
        }}},
        "metaData": {
            "template": body["name"], "setHash": "0", "view": parameters,
            "lastModified": "2026-12-24T00:00:00.000Z", "ipamAddrs": {},
        },
    }]});
    let check = &mut reply["message"][0]["appDef"]["Shop"]["web"]["check"];
    check["send"] = "GET /&lt;a&gt;".into();
    reply
}

fn monitor(password: &Value) -> Value {
    json!({
        "class": "Monitor", "monitorType": "http", "username": "probe",
        "passphrase": {"ciphertext": password, "protected": NOT_ENCRYPTED},
    })
}

fn request() -> RenderRequest {
    RenderRequest::from_json(definition()).unwrap()
}

#[test]
fn a_rendering_has_the_token_and_no_marker() {
    let request = request();
    let sent = request.body().to_string();
    assert!(!sent.contains(TOKEN), "{sent}");
    let rendered = request.read(&reply(&request, monitor)).unwrap();
    assert_eq!((rendered.tenant(), rendered.application()), ("Shop", "web"));
    let block = &rendered.declaration()["Shop"]["web"];
    let token = json!({"secret": TOKEN, "version": "1"});
    assert_eq!(block["check"]["passphrase"], token);
    assert_eq!(block["check"]["send"], "GET /<a>");
    let metadata = &block["constants"]["fast"];
    assert_eq!(metadata["template"], "own/probe");
    let view = json!({"tenant_name": "Shop", "app_name": "web", "send": "GET /<a>"});
    assert_eq!(metadata["view"], view, "FAST keeps this as readable text");
    assert!(metadata.get("lastModified").is_none());
}

#[test]
fn an_optional_password_that_nobody_gave_is_not_a_secret() {
    let mut definition = definition();
    definition["parameters"]["monitor_passphrase"] = "".into();
    let request = RenderRequest::from_json(definition).unwrap();
    let rendered = request.read(&reply(&request, monitor)).unwrap();
    let check = &rendered.declaration()["Shop"]["web"]["check"];
    assert!(check.get("passphrase").is_none(), "{check}");
}

#[test]
fn a_secret_in_an_open_place_is_an_error() {
    let request = request();
    for place in ["remark", "username"] {
        let exposed = |password: &Value| {
            let mut monitor = monitor(password);
            monitor[place] = format!("x{}", password.as_str().unwrap()).into();
            monitor
        };
        let error = request.read(&reply(&request, exposed)).unwrap_err();
        assert_eq!(error, RenderError::Exposed("/monitor_passphrase".into()));
    }
}

#[test]
fn the_value_of_a_secret_is_an_error_and_not_in_it() {
    let refused = |name: &str, value: Value| {
        let mut definition = definition();
        definition["parameters"][name] = value;
        RenderRequest::from_json(definition).unwrap_err()
    };
    let value = refused("monitor_passphrase", "not-a-real-one".into());
    assert_eq!(value, RenderError::Value("/monitor_passphrase".into()));
    let version = refused("monitor_passphrase", json!({"secret": "probe"}));
    assert_eq!(version, RenderError::Version("/monitor_passphrase".into()));
    let token = refused("monitor_passphrase", json!({"secret": "not a name"}));
    assert_eq!(token, RenderError::Token("/monitor_passphrase".into()));
    let text = refused("send", "a &lt; b".into());
    assert_eq!(text, RenderError::Ambiguous("a parameter"));
}

#[test]
fn an_address_from_a_provider_is_refused_before_the_rendering() {
    let template = json!({"title": "probe", "_allOf": [{"_parametersSchema": {"properties": {
        "address": {"type": "string", "ipFromIpam": true},
        "pools": {"items": {"properties": {"from": {"ipFromIpam": true}}}},
        "app_name": {"type": "string"},
    }}}]});
    assert_eq!(request().check_template(&template), Ok(()));
    for name in ["address", "pools"] {
        let mut definition = definition();
        definition["parameters"][name] = "provider".into();
        let request = RenderRequest::from_json(definition).unwrap();
        let error = request.check_template(&template).unwrap_err();
        assert_eq!(error, RenderError::Ipam(name.into()));
    }
    let request = request();
    let mut reserved = reply(&request, monitor);
    reserved["message"][0]["metaData"]["ipamAddrs"] =
        json!({"provider": [{"address": "192.0.2.1"}]});
    assert!(matches!(request.read(&reserved), Err(RenderError::Ipam(_))));
    let escaped = json!({"title": "a &gt; b"});
    let error = request.check_template(&escaped).unwrap_err();
    assert_eq!(error, RenderError::Ambiguous("the template"));
}

#[test]
fn a_reply_without_one_application_is_an_error() {
    let request = request();
    let changed = |change: &dyn Fn(&mut Value)| {
        let mut reply = reply(&request, monitor);
        change(&mut reply["message"][0]);
        request.read(&reply).unwrap_err()
    };
    let second = changed(&|one| one["appDef"]["Shop"]["b"] = json!({"class": "Application"}));
    assert_eq!(second, RenderError::Reply("application"));
    let other = changed(&|one| one["metaData"]["template"] = "own/other".into());
    assert_eq!(other, RenderError::Reply("template"));
    let whole = changed(&|one| one["appDef"]["Shop"]["defaultRouteDomain"] = 1.into());
    assert_eq!(whole, RenderError::Tenant("defaultRouteDomain".into()));
    let common = changed(&|one| {
        let shop = one["appDef"]["Shop"].take();
        one["appDef"] = json!({"class": "ADC", "schemaVersion": "3.0.0", "Common": shop});
    });
    assert_eq!(common, RenderError::Deployment(DeploymentError::Common));
    assert_eq!(
        request.read(&json!({"message": []})),
        Err(RenderError::Reply("application"))
    );
}

#[test]
fn a_name_is_two_plain_parts() {
    for name in ["", "one", "a/b/c", "a/..", "a/b?c", "a b/c"] {
        let mut definition = definition();
        definition["name"] = name.into();
        let error = RenderRequest::from_json(definition).unwrap_err();
        assert_eq!(error, RenderError::Name, "{name}");
    }
}

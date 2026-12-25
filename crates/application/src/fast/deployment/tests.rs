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
    rendering(&request.body()[0], monitor)
}

fn check(request: &RenderRequest) -> Value {
    rendering(&request.check_body().unwrap()[0], monitor)
}

fn rendering(body: &Value, monitor: impl Fn(&Value) -> Value) -> Value {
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
    let send = parameters["send"].as_str().unwrap();
    check["send"] = send.replace('<', "&lt;").replace('>', "&gt;").into();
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
    let rendered = request
        .read(&reply(&request, monitor), Some(&check(&request)))
        .unwrap();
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
    let rendered = request
        .read(&reply(&request, monitor), Some(&check(&request)))
        .unwrap();
    let check = &rendered.declaration()["Shop"]["web"]["check"];
    assert!(check.get("passphrase").is_none(), "{check}");
}

#[test]
fn a_password_that_the_template_makes_is_refused() {
    let mut definition = definition();
    definition["parameters"]["monitor_passphrase"] = "".into();
    let request = RenderRequest::from_json(definition).unwrap();
    let made = |_: &Value| monitor(&"cGFzc3BocmFzZQ==".into());
    let check = rendering(&request.check_body().unwrap()[0], made);
    let error = request
        .read(&reply(&request, made), Some(&check))
        .unwrap_err();
    assert!(matches!(error, RenderError::Deployment(_)), "{error}");
    assert!(error.to_string().contains("/Shop/web/check/passphrase"));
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
        let check = rendering(&request.check_body().unwrap()[0], exposed);
        let error = request
            .read(&reply(&request, exposed), Some(&check))
            .unwrap_err();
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
    assert!(matches!(
        request.read(&reserved, Some(&check(&request))),
        Err(RenderError::Ipam(_))
    ));
    let escaped = json!({"title": "a &gt; b"});
    let error = request.check_template(&escaped).unwrap_err();
    assert_eq!(error, RenderError::Ambiguous("the template"));
}

#[test]
fn a_reply_without_one_application_is_an_error() {
    let request = request();
    let changed = |change: &dyn Fn(&mut Value)| {
        let mut reply = reply(&request, monitor);
        let mut check = check(&request);
        change(&mut reply["message"][0]);
        change(&mut check["message"][0]);
        request.read(&reply, Some(&check)).unwrap_err()
    };
    let second = changed(&|one| one["appDef"]["Shop"]["b"] = json!({"class": "Application"}));
    assert_eq!(second, RenderError::Reply("application"));
    let other = changed(&|one| one["metaData"]["template"] = "own/other".into());
    assert_eq!(other, RenderError::Reply("template"));
    let whole = changed(&|one| one["appDef"]["Shop"]["defaultRouteDomain"] = 1.into());
    assert_eq!(whole, RenderError::Tenant("defaultRouteDomain".into()));
    let domains = changed(&|one| one["appDef"]["Shop"][COMMON_ROUTE_DOMAINS] = false.into());
    assert_eq!(domains, RenderError::Tenant(COMMON_ROUTE_DOMAINS.into()));
    let common = changed(&|one| {
        let shop = one["appDef"]["Shop"].take();
        one["appDef"] = json!({"class": "ADC", "schemaVersion": "3.0.0", "Common": shop});
    });
    assert_eq!(common, RenderError::Deployment(DeploymentError::Common));
    assert_eq!(
        request.read(&json!({"message": []}), None),
        Err(RenderError::Reply("application"))
    );
}

#[test]
fn a_text_that_changes_other_parts_is_refused() {
    let request = request();
    let check = check(&request);
    let good = reply(&request, monitor);
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut reply = good.clone();
        change(&mut reply["message"][0]["appDef"]["Shop"]["web"]);
        request.read(&reply, Some(&check)).unwrap_err()
    };
    let changed = RenderError::Structure("/send".into());
    assert_eq!(refused(&|web| web["check"]["remark"] = "b".into()), changed);
    assert_eq!(
        refused(&|web| web["check"]["username"] = "b".into()),
        changed
    );
    assert_eq!(refused(&|web| web["check"]["send"] = json!(["a"])), changed);
    assert_eq!(refused(&|web| web["other"] = json!({})), changed);
    // A template can change the form of a text, such as `\\n` to a new line.
    let mut other = good.clone();
    other["message"][0]["appDef"]["Shop"]["web"]["check"]["send"] = "GET\n".into();
    assert!(request.read(&other, Some(&check)).is_ok());
    let missing = request.read(&good, None).unwrap_err();
    assert_eq!(missing, RenderError::Check("/send".into()));
}

#[test]
fn only_a_text_with_other_characters_needs_a_check() {
    let needs = |text: &str| {
        let mut definition = definition();
        definition["parameters"]["send"] = text.into();
        let request = RenderRequest::from_json(definition).unwrap();
        request.check_body().is_some()
    };
    for text in [
        "",
        "Shop 1",
        "192.0.2.1%2/24",
        "2001:db8::1",
        "/Common/http",
        "a=1",
    ] {
        assert!(!needs(text), "{text}");
    }
    for text in [
        "a\"b", "a'b", "a\\b", "a\nb", "a: b", "a, b", "[a", "{a", "a #b", " a", "é",
    ] {
        assert!(needs(text), "{text}");
    }
}

/// The templates for HTTP and others of F5 give this setting with its default.
#[test]
fn the_default_of_a_tenant_setting_is_left_out() {
    let request = request();
    let mut replies = [reply(&request, monitor), check(&request)];
    for reply in &mut replies {
        reply["message"][0]["appDef"]["Shop"][COMMON_ROUTE_DOMAINS] = true.into();
    }
    let rendered = request.read(&replies[0], Some(&replies[1])).unwrap();
    let tenant = rendered.declaration()["Shop"].as_object().unwrap();
    assert!(!tenant.contains_key(COMMON_ROUTE_DOMAINS));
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

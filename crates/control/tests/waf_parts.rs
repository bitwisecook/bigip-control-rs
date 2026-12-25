// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Every part of a WAF policy and every field that the catalogue lets a
//! program write: made, changed, cleared, deleted and put back, through HTTPS
//! and through the device shell. After each step the entities and the policy
//! document say the same.

use std::collections::BTreeMap;

use base64::Engine as _;
use bigip_adaptor::codec::asm::document_view;
use bigip_control::blocking::{self, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, Problem, Read, Value};
use bigip_object::{Field, FieldState, Form, Kind, Presence, UnreadReason};
use bigip_planner::waf;
use bigip_transport::{HttpExchange as _, HttpRequest, ShellCarrier, ShellReply, ShellRequest};
use bigip_transport_fixture::{Device, Point};
use serde_json::json;

const POLICY: &str = "/P/wp";
const ID: &str = "wpid";

/// The device shell: answers the lines of asm over shell from the device.
struct Shell(Device);

impl ShellCarrier for Shell {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        assert!(request.command.starts_with("perl "));
        let input = String::from_utf8(request.input.clone().unwrap_or_default()).unwrap();
        let mut stdout = Vec::new();
        for line in input.lines() {
            let line: serde_json::Value = serde_json::from_str(line).unwrap();
            let text = |name: &str| line[name].as_str().unwrap_or_default().to_owned();
            let request = HttpRequest::new(&text("method"), text("path")).json(&text("body"));
            let reply = self.0.exchange(call, &request)?;
            let body = base64::engine::general_purpose::STANDARD.encode(&reply.body);
            stdout.extend(
                json!({"status": reply.status, "body": body})
                    .to_string()
                    .bytes(),
            );
            stdout.push(b'\n');
        }
        Ok(ShellReply {
            stdout,
            stderr: vec![],
            exit: Some(0),
        })
    }
}

fn device() -> Device {
    let device = Device::default();
    // The service gives each of these fields, also at its default.
    let fields = json!({"enforcementMode": "blocking", "description": "start",
        "protocolIndependent": false, "enablePassiveMode": false,
        "general": {"enforcementReadinessPeriod": 7, "maskCreditCardNumbersInRequest": true,
            "pathParameterHandling": "as-parameters", "triggerAsmIruleEvent": "disabled",
            "trustXff": false, "enableEventCorrelation": true,
            "allowedResponseCodes": [400, 404], "customXffHeaders": [],
            "useDynamicSessionIdInUrl": false},
        "data-guard": {"enabled": true, "creditCardNumbers": true, "usSocialSecurityNumbers": true,
            "customPatterns": false, "exceptionPatterns": false, "fileContentDetection": false,
            "maskData": true, "enforcementMode": "ignore-urls-in-list", "enforcementUrls": [],
            "lastCcnDigitsToExpose": 4, "lastSsnDigitsToExpose": 4},
        "csrf-protection": {"enabled": true, "expirationTimeInSeconds": "disabled", "sslOnly": false},
        "behavioral-enforcement": {"enableBehavioralEnforcement": false},
        "cookie-settings": {"maximumCookieHeaderLength": "8192"},
        "header-settings": {"maximumHttpHeaderLength": "8192"},
        "database-protection": {"databaseProtectionEnabled": false, "userSource": "apm"},
        "antivirus": {"inspectHttpUploads": false},
        "login-enforcement": {"authenticatedUrls": [], "expirationTimePeriod": "disabled",
            "logoutUrls": []},
        "ip-intelligence": {"enabled": false},
        "redirection-protection": {"redirectionProtectionEnabled": false},
        "deception-settings": {"enableResponsePageByAttackType": false,
            "enableCustomResponses": false, "responseStatusCodes": [],
            "serverTechnologyReference": {"serverTechnologyName": "PHP",
                "link": "https://localhost/mgmt/tm/asm/server-technologies/t1"}},
        "policy-builder": {"fullyAutomatic": false, "learningMode": "automatic",
            "autoApply": {"frequency": "real-time"}},
        "signature-settings": {"minimumAccuracyForAutoAddedSignatures": "low",
            "signatureStaging": true}});
    device.add_waf_policy_at(ID, POLICY, &fields);
    let default = json!({"id": "b0", "measurementPeriod": 900,
        "bruteForceProtectionForAllLoginPages": false,
        "detectionCriteria": {"action": "alarm", "failedLoginAttemptsRateReached": 100}});
    add_parts(&device, default);
    let sets = [("s1", "Generic"), ("s2", "Other set: 100%")];
    device.state().waf.signature_sets = sets.map(|(id, n)| (id.into(), n.into())).into();
    device.state().waf.server_technologies = [("t1", "PHP"), ("t2", "Nginx")]
        .map(|(id, n)| (id.into(), n.into()))
        .into();
    device
}

/// The parts that others name, and those that the service makes.
fn add_parts(device: &Device, default: serde_json::Value) {
    let url = |id: &str, name: &str| {
        let profile = json!({"headerName": "*", "headerValue": "*", "headerOrder": "default",
            "type": "form-data", "decodeValueAsBase64": "disabled"});
        json!({"id": id, "protocol": "https", "name": name, "type": "explicit",
            "urlContentProfiles": [profile]})
    };
    let entry = |id: &str, name: &str| json!({"id": id, "name": name});
    let end = |id: &str, name: &str| {
        let link = format!("https://localhost/mgmt/tm/asm/policies/{ID}/urls/{id}");
        json!({"link": link, "protocol": "https", "name": name})
    };
    let flow = json!({"id": "f1", "fromUrlReference": end("u1", "/from"),
        "toUrlReference": end("u2", "/to"), "method": "GET"});
    let page = json!({"id": "r1", "responsePageType": "default", "responseActionType": "default"});
    let ajax = json!({"id": "r2", "responsePageType": "ajax", "ajaxEnabled": false,
        "ajaxActionType": "alert-popup", "ajaxPopupMessage": "no"});
    let section = json!({"id": "c1", "sectionType": "data-guard", "comment": "",
        "parentInheritanceStatus": "optional", "childInheritanceStatus": "accepted"});
    let segment = json!({"id": "s1", "name": "seg", "level": "global", "type": "explicit"});
    let two = |id: &str, one: &str, other: &str| {
        vec![
            entry(&format!("{id}1"), one),
            entry(&format!("{id}2"), other),
        ]
    };
    let mut state = device.state();
    let parts = &mut state.waf.by_id.get_mut(ID).unwrap().parts;
    for (route, items) in [
        (
            "urls",
            vec![url("u0", "/login"), url("u1", "/from"), url("u2", "/to")],
        ),
        ("brute-force-attack-preventions", vec![default]),
        ("json-profiles", two("j", "Default", "two")),
        ("plain-text-profiles", two("p", "Default", "two")),
        ("access-profiles", two("a", "jwt1", "jwt2")),
        ("parameters", vec![segment]),
        ("flows", vec![flow]),
        ("response-pages", vec![page, ajax]),
        ("sections", vec![section]),
    ] {
        parts.insert(route.into(), items);
    }
    for (route, names) in [
        (
            "file-content-detection-formats",
            ["PDF - Portable", "PE - Windows"],
        ),
        (
            "sub-violations/evasions",
            ["Trailing slash", "Multiple decoding"],
        ),
        (
            "sub-violations/http-protocols",
            [
                "Check maximum number of parameters",
                "Several Content-Length headers",
            ],
        ),
        ("signature-systems", ["General Database", "ReactJS"]),
        ("attack-types", ["XPath Injection", "Buffer Overflow"]),
        ("violations", ["VIOL_EVASION", "VIOL_HTTP_PROTOCOL"]),
    ] {
        let names = names.iter().enumerate();
        let names = names.map(|(at, name)| (format!("e{at}"), (*name).to_owned()));
        let route = format!("/mgmt/tm/asm/{route}");
        state.waf.entities.insert(route, names.collect());
    }
}

fn open(driver: Driver) -> blocking::Adaptor {
    blocking::Adaptor::open([("east-a", driver)], Providers::in_memory()).unwrap()
}

/// The two carriers of the WAF routes, each with a device of its own.
fn carriers() -> [(&'static str, Device, blocking::Adaptor); 2] {
    let https = device();
    let rest = RestDriver::new(Connection::exchange(https.clone()));
    let shell = device();
    let connection = Connection::shell(Shell(shell.clone())).with_account("admin");
    let asm = Connection::asm_shell(&connection).unwrap();
    let tmsh = TmshDriver::new(Connection::tmsh(shell.clone()));
    [
        ("https", https, open(rest.into())),
        ("shell", shell, open(Driver::from(tmsh).with_asm(asm))),
    ]
}

fn policy() -> ObjectRef {
    ObjectRef::new("asm/policy", POLICY)
}

fn known(kind: &Kind) -> &'static [Field] {
    &bigip_adaptor::schema()
        .get(kind)
        .expect("a known kind")
        .fields
}

/// A kind of part, a name for a new one, and the values that switch its other
/// settings on.
type Case = (Kind, &'static str, Vec<(&'static str, Value)>);

/// The kinds of the parts of a policy. A setting that needs one value of
/// another one comes in the case that has this value.
fn parts() -> Vec<Case> {
    let kinds = known(&policy().kind).iter().filter_map(|f| match &f.form {
        Form::Parts(kind) => Some(kind.clone()),
        _ => None,
    });
    kinds
        .flat_map(|kind| {
            cases(kind.path().as_ref())
                .into_iter()
                .map(move |(name, on)| (kind.clone(), name, on))
        })
        .collect()
}

fn cases(kind: &str) -> Vec<(&'static str, Vec<(&'static str, Value)>)> {
    let wildcard = || ("type", Value::from("wildcard"));
    let cors = |mode: &str| ("cors-enforcement-mode", Value::from(mode));
    let name = match kind {
        "asm/policy/url" => {
            let explicit = "https:/a:b/{policy}";
            let from = ("rendering-in-frames", "only-from".into());
            let replace = ("cors-allow-origins-mode", "replace-with".into());
            return vec![
                (explicit, vec![cors("disabled")]),
                (explicit, vec![from, cors("enforce")]),
                (
                    "https:/a*",
                    vec![wildcard(), cors("replace-headers"), replace],
                ),
            ];
        }
        "asm/policy/websocket-url" => {
            return vec![
                ("wss:/a:b/{policy}", vec![cors("enforce")]),
                ("wss:/a*", vec![wildcard()]),
            ];
        }
        "asm/policy/response-page" => {
            let action = |value: &str| vec![("action", value.into())];
            let ajax = |value: &str| vec![("type", "ajax".into()), ("ajax-action", value.into())];
            return vec![
                (
                    "default",
                    [action("custom"), vec![("type", "default".into())]].concat(),
                ),
                (
                    "default",
                    [action("redirect"), vec![("type", "default".into())]].concat(),
                ),
                ("ajax", ajax("alert-popup")),
                ("ajax", ajax("custom")),
                ("ajax", ajax("redirect")),
            ];
        }
        "asm/policy/csrf-url" => {
            let list = ("required-parameters", "from-parameters-list".into());
            return vec![("POST:/c:*", vec![list])];
        }
        "asm/policy/ip-exception" => {
            let never = ("block-requests", "never".into());
            return vec![
                ("192.0.2.0/255.255.255.0", vec![never]),
                ("2001:db8::5/ffff::", vec![]),
            ];
        }
        "asm/policy/redirection-domain" => {
            return vec![("one.example", vec![]), ("*", vec![wildcard()])];
        }
        "asm/policy/parameter" => return vec![("new-one", vec![]), ("new*", vec![wildcard()])],
        "asm/policy/url-parameter" => {
            return vec![
                ("https:/from a user", vec![]),
                ("https:/from *", vec![wildcard()]),
            ];
        }
        "asm/policy/flow-parameter" => {
            let (one, all) = (
                "https:/from https:/to GET a user",
                "https:/from https:/to GET *",
            );
            return vec![(one, vec![]), (all, vec![wildcard()])];
        }
        "asm/policy/flow" => {
            return vec![
                ("https:/login https:/to POST", vec![]),
                ("- https:/to GET", vec![]),
            ];
        }
        "asm/policy/microservice" => "svc.example:/api/*",
        "asm/policy/navigation-parameter" => "/a:nav",
        "asm/policy/ssrf-host" => "fe80::/10",
        "asm/policy/section" => "data-guard",
        "asm/policy/deception-response-page" => "200",
        "asm/policy/signature-set" => "Other set: 100%",
        "asm/policy/disallowed-geolocation" => "NZ",
        "asm/policy/server-technology" => "Nginx",
        "asm/policy/host-name" => "shop.example",
        "asm/policy/login-page" | "asm/policy/brute-force" => "https:/login",
        _ => "new-one",
    };
    vec![(name, vec![])]
}

/// Two values that fit a table or a reference, in the order that the service gives.
fn rows(field: &str) -> Option<[&'static str; 2]> {
    Some(match field {
        "allowed-response-codes" => ["400\n404", "503"],
        "access-profile" => ["jwt1", "jwt2"],
        "json-profile" | "plain-text-profile" => ["Default", "two"],
        "rule" => ["content:\"one two\"; nocase;", "content:\"two\"; nocase;"],
        "attack-type" => ["XPath Injection", "Buffer Overflow"],
        "systems" => ["General%20Database", "General%20Database\nReactJS"],
        "signatures" => ["one word", "one word\ntwo"],
        "content-profiles" => [
            "* * form-data - disabled",
            "Content-Type *a%20b* json two required\n* * do-nothing - disabled",
        ],
        "cors-allowed-headers" | "cors-exposed-headers" => ["X-One", "X-One\nX-Two"],
        "cors-allowed-methods" => ["GET", "GET\nPOST"],
        "cors-allowed-origins" => [
            "https one.example 8443 true",
            "http one.example all false\nhttps two.example all true",
        ],
        "data-guard-file-content-formats" => ["PDF - Portable", "PE - Windows"],
        "deception-server-technology" => ["PHP", "Nginx"],
        "dynamic-flows" => ["<a%20href=%22 /c[0-9]+ %22", "- %2D -"],
        "evasion-overrides" => [
            "Trailing%20slash true false -",
            "Multiple%20decoding true true maxDecodingPasses=3",
        ],
        "http-protocol-overrides" => [
            "Check%20maximum%20number%20of%20parameters true false maxParams=123",
            "Check%20maximum%20number%20of%20parameters false false maxParams=500",
        ],
        "ip-intelligence-categories" => [
            "Spam%20Sources true true\nTor%20Proxies false false",
            "Spam%20Sources false true\nTor%20Proxies true false",
        ],
        "key-files" => [
            "one.json {%22keys%22:[{%22kty%22:%22RSA%22,%22x5c%22:[%22QQ==%22]}]}",
            "two.json {%22keys%22:[{%22kty%22:%22RSA%22,%22alg%22:%22RS256%22,%22x5c%22:[%22QQ==%22]}]}",
        ],
        "location-name" => ["authorization", "access_token"],
        "logout-urls" => [
            "https:/login bye%20now -",
            "https:/from - stay\nhttps:/to - -",
        ],
        "metachar-overrides" => ["0x3c true", "0x3c false\n0x3e true"],
        "method-overrides" => ["GET true", "DELETE false\nGET true"],
        "positional-parameters" => ["2 seg", "3 seg"],
        "violation-overrides" => [
            "VIOL_EVASION true false true",
            "VIOL_HTTP_PROTOCOL false true true",
        ],
        _ => return None,
    })
}

/// Two values that fit a field.
fn values(field: &Field) -> [Value; 2] {
    if let Some(rows) = rows(&field.name) {
        return rows.map(Value::from);
    }
    match field.form {
        Form::Flag => [Value::Flag(true), Value::Flag(false)],
        Form::Integer => [Value::Integer(10), Value::Integer(20)],
        Form::Text => {
            let word = |at: usize, other: &str| {
                let keyword = field.keywords.get(at).map(ToString::to_string);
                Value::Text(keyword.unwrap_or_else(|| other.into()).into())
            };
            [word(0, "one {policy}"), word(1, "two")]
        }
        ref other => panic!("{}: no value for {other:?}", field.name),
    }
}

/// The fields of a policy or a part that a change can write, without the
/// collections of parts.
fn writable(kind: &Kind) -> impl Iterator<Item = &'static Field> {
    let entry = bigip_adaptor::catalogue().kind(&kind.path()).unwrap();
    let fixed: Vec<_> = entry
        .fields
        .into_iter()
        .filter(|f| f.replace_only)
        .collect();
    let all = known(kind).iter();
    all.filter(|f| {
        !f.device
            && !f.unproven_write
            && !matches!(f.form, Form::Parts(_))
            && f.form.block().is_none()
    })
    .filter(move |f| !fixed.iter().any(|other| *other.name == *f.name))
}

type Facts = BTreeMap<String, String>;

/// Each field of the policy and of each part, from the entities, after a check that the policy
/// document gives the same.
fn facts(device: &Device, adaptor: &blocking::Adaptor) -> Facts {
    let of = |view: &bigip_control::View, document: bool| -> Facts {
        let observation = view.observation(&policy()).expect("the policy");
        let mut facts = Facts::new();
        for field in writable(&policy().kind) {
            if let Some(value) = observation.field(&field.name).value() {
                facts.insert(field.name.to_string(), value.to_string());
            }
        }
        for (name, part) in &observation.parts {
            // A document has no flows and no sections.
            let kind = part.key.kind.path();
            if document
                && matches!(
                    kind.as_str(),
                    "asm/policy/flow" | "asm/policy/flow-parameter" | "asm/policy/section"
                )
            {
                continue;
            }
            facts.insert(name.to_string(), String::new());
            for (field, state) in &part.fields {
                if let Some(value) = state.value() {
                    facts.insert(format!("{name}.{field}"), value.to_string());
                }
            }
        }
        facts
    };
    let view = adaptor.device("east-a").unwrap();
    let loaded = view.load(&Call::new(), &[policy()]).unwrap();
    let entities = of(&loaded, true);
    let link = json!({"policyReference": {"link": format!("https://localhost/x/{ID}")}});
    let task = device.state().waf.export(&link).unwrap();
    let text = task["result"]["file"].as_str().unwrap().to_owned();
    let document = of(&document_view("east-a", &text, false).unwrap(), true);
    assert_eq!(entities, document);
    of(&loaded, false)
}

fn change(
    adaptor: &blocking::Adaptor,
    edit: impl FnOnce(&mut blocking::Transaction),
) -> Result<blocking::CommitOutcome, Error> {
    let mut tx = adaptor.device("east-a")?.transaction(None);
    edit(&mut tx);
    tx.accept_irreversible();
    let mut outcome = tx.commit(&Call::new())?;
    assert!(outcome.is_committed(), "{:?}", outcome.run().status());
    outcome.accept_irreversible();
    Ok(outcome)
}

fn revert(outcome: &blocking::CommitOutcome) {
    assert!(outcome.revert(&Call::new()).unwrap().is_committed());
}

/// The first or the second value of each field that a program can set, with the
/// switches of a case.
fn settings(kind: &Kind, on: &[(&'static str, Value)], at: usize) -> BTreeMap<String, Value> {
    let fields = || writable(kind);
    let switch = |name: &str| -> Option<Value> {
        let given = on.iter().find(|(field, _)| *field == name);
        let needed = fields()
            .flat_map(|field| waf::switches(kind, &field.name))
            .find(|switch| switch.field == name);
        given
            .map(|(_, value)| value.clone())
            .or_else(|| needed?.on.first().cloned())
    };
    let mut all: BTreeMap<String, Value> = fields()
        .map(|field| {
            let value = switch(&field.name).unwrap_or_else(|| values(field)[at].clone());
            (field.name.to_string(), value)
        })
        .collect();
    // Only the default protection has this one.
    all.remove("for-all-login-pages");
    let key = |name: &str| {
        let given = on.iter().find(|(field, _)| *field == name);
        given.map(|(_, value)| value.clone()).or_else(|| {
            let field = known(kind).iter().find(|field| *field.name == *name)?;
            Some(field.form.read(field.omitted.as_deref()?))
        })
    };
    loop {
        let given = all.clone();
        let now = |name: &str| given.get(name).cloned().or_else(|| key(name));
        all.retain(|name, _| waf::off(kind, name, now, true).is_none());
        if all.len() == given.len() {
            return all;
        }
    }
}

/// Sets each field to its first or its second value.
fn set_all(
    tx: &mut blocking::Transaction,
    key: &ObjectRef,
    on: &[(&'static str, Value)],
    at: usize,
) {
    for (name, value) in settings(&key.kind, on, at) {
        tx.set(key, &[&name], value);
    }
}

/// Gives each field that has a default its default. False if there is none. A
/// field that shows its default already needs no write.
fn clear_all(adaptor: &blocking::Adaptor, key: &ObjectRef) -> bool {
    let mut fields = writable(&key.kind)
        .filter(|f| f.omitted.is_some())
        .peekable();
    if fields.peek().is_none() {
        return false;
    }
    let mut tx = adaptor.device("east-a").unwrap().transaction(None);
    fields.for_each(|f| tx.clear(key, &[&f.name]));
    tx.accept_irreversible();
    tx.commit(&Call::new()).unwrap();
    true
}

/// Runs each step on one part kind, and gives the facts after each.
fn exercise(device: &Device, adaptor: &blocking::Adaptor, case: &Case) -> Vec<Facts> {
    let (kind, name, on) = case;
    let part = policy().part(kind.path().as_ref(), name);
    let start = facts(device, adaptor);
    let is_there = start.keys().any(|key| key.ends_with(&format!("/{name}")))
        && matches!(
            kind.path().as_ref(),
            "asm/policy/response-page" | "asm/policy/section"
        );
    let first = || settings(kind, on, 0);
    let made = if is_there {
        change(adaptor, |tx| set_all(tx, &part, on, 0)).unwrap()
    } else {
        let mut fields: Vec<(String, Value)> = first().into_iter().collect();
        fields.extend(
            on.iter()
                .map(|(name, value)| ((*name).to_owned(), value.clone())),
        );
        change(adaptor, |tx| tx.add(&part, fields)).unwrap()
    };
    let new = facts(device, adaptor);
    let mut seen = vec![start.clone(), new.clone()];
    if !first().is_empty() {
        let changed = change(adaptor, |tx| set_all(tx, &part, on, 1)).unwrap();
        seen.push(facts(device, adaptor));
        assert_ne!(seen[2], new, "{kind}");
        revert(&changed);
        assert_eq!(
            facts(device, adaptor),
            new,
            "{kind}: the inverse of a change"
        );
    }
    if is_there {
        revert(&made);
        assert_eq!(facts(device, adaptor), start, "{kind}");
        return seen;
    }
    if clear_all(adaptor, &part) {
        seen.push(facts(device, adaptor));
    }
    let before = facts(device, adaptor);
    let deleted = change(adaptor, |tx| tx.delete(&part)).unwrap();
    assert_eq!(facts(device, adaptor), start, "{kind}: deleted");
    revert(&deleted);
    let after = facts(device, adaptor);
    assert_eq!(after, before, "{kind}: the inverse of a delete");
    change(adaptor, |tx| tx.delete(&part)).unwrap();
    seen
}

/// A case can give each field of its kind that the test can write.
#[test]
fn the_cases_give_each_field_of_each_part() {
    let mut missing: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (kind, ..) in parts() {
        let fields = writable(&kind).map(|field| field.name.to_string());
        missing.insert(kind.path().clone(), fields.collect());
    }
    assert_eq!(missing.len(), 28);
    for (kind, _, on) in parts() {
        let given = settings(&kind, &on, 0);
        let fields = missing.get_mut(kind.path().as_str()).unwrap();
        fields.retain(|name| !given.contains_key(name));
    }
    missing.retain(|_, fields| !fields.is_empty());
    let default = (
        "asm/policy/brute-force".into(),
        vec!["for-all-login-pages".into()],
    );
    assert_eq!(missing, BTreeMap::from([default]));
}

#[test]
fn every_part_and_field_works_on_each_carrier_and_in_the_document() {
    let parts = parts();
    let runs = carriers().map(|(carrier, device, adaptor)| {
        let seen: Vec<Vec<Facts>> = parts
            .iter()
            .map(|case| exercise(&device, &adaptor, case))
            .collect();
        assert!(!device.state().waf.by_id[ID].modified, "{carrier}");
        seen
    });
    assert_eq!(runs[0], runs[1], "the carriers give the same");
}

#[test]
fn every_field_of_a_policy_works_on_each_carrier_and_in_the_document() {
    let runs = carriers().map(|(carrier, device, adaptor)| {
        clear_all(&adaptor, &policy());
        let start = facts(&device, &adaptor);
        // One commit gives each switch and each setting under it.
        let made = change(&adaptor, |tx| set_all(tx, &policy(), &[], 0)).unwrap();
        revert(&made);
        assert_eq!(facts(&device, &adaptor), start, "{carrier}");
        change(&adaptor, |tx| set_all(tx, &policy(), &[], 0)).unwrap();
        let first = facts(&device, &adaptor);
        let changed = change(&adaptor, |tx| set_all(tx, &policy(), &[], 1)).unwrap();
        let second = facts(&device, &adaptor);
        for field in writable(&policy().kind) {
            assert!(second.contains_key(&*field.name), "{}", field.name);
        }
        assert_ne!(first, second);
        revert(&changed);
        assert_eq!(facts(&device, &adaptor), first);
        assert!(clear_all(&adaptor, &policy()));
        [first, second, facts(&device, &adaptor)]
    });
    assert_eq!(runs[0], runs[1], "the carriers give the same");
}

#[test]
fn a_signature_set_that_the_device_does_not_have_is_not_sent() {
    for (carrier, device, adaptor) in carriers() {
        let set = policy().part("asm/policy/signature-set", "Unknown");
        let mut tx = adaptor.device("east-a").unwrap().transaction(None);
        tx.add(&set, [("block".to_owned(), Value::Flag(true))]);
        let refused = tx.commit(&Call::new()).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.waf.part", "{carrier}");
        let state = device.state();
        let bulk = |(method, path): &&(String, String)| method == "POST" && path.contains("/bulk");
        assert_eq!(state.log.iter().filter(bulk).count(), 0, "{carrier}");
    }
}

#[test]
fn a_policy_that_the_account_does_not_see_is_not_absent() {
    for (carrier, device, adaptor) in carriers() {
        let partition = POLICY.trim_start_matches('/').split('/').next().unwrap();
        device.state().hidden.insert(partition.to_owned());
        let url = policy().part("asm/policy/url", "https:/new");
        let edits: [&dyn Fn(&mut blocking::Transaction); 4] = [
            &|tx| tx.set(&policy(), &["description"], Value::Text("two".into())),
            &|tx| tx.add(&url, [("method".to_owned(), Value::Text("GET".into()))]),
            &|tx| tx.set(&url, &["method"], Value::Text("GET".into())),
            &|tx| tx.delete(&url),
        ];
        for (at, edit) in edits.iter().enumerate() {
            let mut tx = adaptor.device("east-a").unwrap().transaction(None);
            edit(&mut tx);
            let refused = tx.commit(&Call::new()).unwrap_err();
            let problem = refused.problem();
            assert_eq!(
                problem.code, "bigip.preview.incomplete-baseline",
                "{carrier} {at}"
            );
            assert!(
                !device
                    .state()
                    .log
                    .iter()
                    .any(|(_, path)| path.contains("/bulk"))
            );
        }
    }
}

#[test]
fn a_build_without_a_settings_resource_keeps_the_other_fields() {
    for (carrier, device, adaptor) in carriers() {
        {
            let mut state = device.state();
            let held = state.waf.by_id.get_mut(ID).unwrap();
            held.fields.remove("policy-builder");
        }
        let handle = adaptor.device("east-a").unwrap();
        let view = handle.load(&Call::new(), &[policy()]).unwrap();
        let seen = view.observation(&policy()).expect("the policy");
        assert_eq!(seen.field("trust-xff").value(), Some(&Value::Flag(false)));
        let missing = seen.field("learning-mode");
        assert!(
            matches!(missing, bigip_object::FieldState::Unread(_)),
            "{carrier}: {missing:?}"
        );
        let mut tx = handle.transaction(None);
        tx.set(&policy(), &["learning-mode"], Value::Text("manual".into()));
        assert!(tx.commit(&Call::new()).is_err(), "{carrier}");
        let state = device.state();
        let bulk = |(method, path): &&(String, String)| method == "POST" && path.contains("/bulk");
        assert_eq!(state.log.iter().filter(bulk).count(), 0, "{carrier}");
    }
}

#[test]
fn data_guard_and_its_details_change_in_one_request() {
    for (carrier, device, adaptor) in carriers() {
        let commit = |fields: &[(&str, bool)]| {
            let mut tx = adaptor.device("east-a").unwrap().transaction(None);
            for (name, value) in fields {
                tx.set(&policy(), &[name], Value::Flag(*value));
            }
            tx.commit(&Call::new())
        };
        let (on, mask) = ("data-guard-enabled", "data-guard-mask-data");
        let held = || device.state().waf.by_id[ID].fields["data-guard"].clone();
        let off = json!({"enabled": false, "enforcementMode": "ignore-urls-in-list", "enforcementUrls": []});
        assert!(commit(&[(on, false)]).unwrap().is_committed());
        assert_eq!(held(), off, "{carrier}");

        // The device would answer 200 and drop the value.
        let refused = commit(&[(mask, true)]).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.units.field");
        assert!(refused.problem().message.contains(on), "{refused:?}");

        let outcome = commit(&[(on, true), (mask, true)]).unwrap();
        assert!(outcome.is_committed());
        assert_eq!(
            (&held()["enabled"], &held()["maskData"]),
            (&json!(true), &json!(true))
        );
        revert(&outcome);
        assert_eq!(held(), off, "{carrier}");

        // The device keeps the URLs while data guard is off.
        let outcome = change(&adaptor, |tx| {
            tx.set(&policy(), &[on], true.into());
            tx.set(&policy(), &[mask], true.into());
            tx.set(
                &policy(),
                &["data-guard-enforcement-urls"],
                "/a\n/b*".into(),
            );
        });
        revert(&outcome.unwrap());
        assert_eq!(held(), off, "{carrier}");
        let urls = commit_urls(&adaptor, "/c");
        assert_eq!(held()["enforcementUrls"], json!(["/c"]), "{carrier}");
        revert(&urls);
        assert_eq!(held(), off, "{carrier}");
    }
}

fn commit_urls(adaptor: &blocking::Adaptor, urls: &str) -> blocking::CommitOutcome {
    change(adaptor, |tx| {
        tx.set(&policy(), &["data-guard-enforcement-urls"], urls.into());
    })
    .unwrap()
}

fn commit(
    adaptor: &blocking::Adaptor,
    fields: &[(&str, Value)],
) -> Result<blocking::CommitOutcome, Error> {
    let mut tx = adaptor.device("east-a")?.transaction(None);
    for (name, value) in fields {
        tx.set(&policy(), &[name], value.clone());
    }
    tx.commit(&Call::new())
}

/// The device forgets the days and the times with another frequency, so the plan
/// clears them, and a revert gives them back.
#[test]
fn a_revert_gives_the_schedule_of_the_automatic_apply_back() {
    for (carrier, device, adaptor) in carriers() {
        let held = || device.state().waf.by_id[ID].fields["policy-builder"]["autoApply"].clone();
        let (frequency, all_days) = ("auto-apply-frequency", "auto-apply-on-all-days");
        let monday = "auto-apply-on-mondays";
        let (all_times, start) = ("auto-apply-at-all-times", "auto-apply-start-time");

        // The device would answer 200 and drop each value.
        for (fields, switch) in [
            (vec![(all_days, false.into())], frequency),
            (vec![(start, "09:00".into())], frequency),
            (
                vec![(frequency, "scheduled".into()), (monday, true.into())],
                all_days,
            ),
            (
                vec![(frequency, "scheduled".into()), (start, "09:00".into())],
                all_times,
            ),
        ] {
            let refused = commit(&adaptor, &fields).unwrap_err();
            assert_eq!(refused.problem().code, "bigip.units.field");
            assert!(refused.problem().message.contains(switch), "{refused:?}");
        }

        let made = commit(
            &adaptor,
            &[
                (frequency, "scheduled".into()),
                (all_days, false.into()),
                (monday, true.into()),
                (all_times, false.into()),
                (start, "09:00".into()),
            ],
        )
        .unwrap();
        assert!(made.is_committed());
        let schedule = held();
        assert_eq!(schedule["applyOnMondays"], true);
        assert_eq!(schedule["startTime"], "09:00");
        assert_eq!(schedule["endTime"], "23:59");

        let one = commit(&adaptor, &[(start, "10:00".into())]).unwrap();
        assert_eq!(held()["applyOnMondays"], true, "{carrier}");
        revert(&one);
        assert_eq!(held(), schedule);

        for (name, value) in [
            ("learning-mode", Value::from("manual")),
            (frequency, "never".into()),
            (all_days, true.into()),
            (all_times, true.into()),
        ] {
            let outcome = commit(&adaptor, &[(name, value)]).unwrap();
            assert!(outcome.is_committed(), "{name}");
            assert_ne!(held(), schedule);
            revert(&outcome);
            assert_eq!(held(), schedule, "{carrier} {name}");
        }

        // The change removes a value that the same transaction keeps.
        let both = [(frequency, "never".into()), (start, "09:00".into())];
        let refused = commit(&adaptor, &both).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.preview.path");
        assert!(refused.problem().message.contains(start), "{refused:?}");
        assert_eq!(held(), schedule);
    }
}

#[test]
fn lists_and_patterns_go_to_the_service_in_its_own_form() {
    for (carrier, device, adaptor) in carriers() {
        let held = || device.state().waf.by_id[ID].fields["general"].clone();
        let before = held();
        let pattern = r"\/sid=(\w+)\?x\\";
        let outcome = commit(
            &adaptor,
            &[
                ("allowed-response-codes", "503\n400".into()),
                ("custom-xff-headers", "X-Two\nX-One".into()),
                ("use-dynamic-session-id-in-url", true.into()),
                ("dynamic-session-id-in-url", pattern.into()),
            ],
        )
        .unwrap();
        assert!(outcome.is_committed());
        let now = held();
        assert_eq!(now["allowedResponseCodes"], json!([400, 503]));
        assert_eq!(now["customXffHeaders"], json!(["X-One", "X-Two"]));
        assert_eq!(now["dynamicSessionIdInUrl"], pattern);
        // The service sorts both, so this changes nothing.
        let applies = device.state().waf.applies;
        let again = [
            ("allowed-response-codes", "503\n400".into()),
            ("custom-xff-headers", "X-Two\nX-One".into()),
        ];
        commit(&adaptor, &again).unwrap();
        assert_eq!(device.state().waf.applies, applies, "{carrier}");
        revert(&outcome);
        assert_eq!(held(), before, "{carrier}");

        for (name, text) in [
            ("allowed-response-codes", "400\nnone"),
            ("custom-xff-headers", "X-One\n\nX-Two"),
        ] {
            let refused = commit(&adaptor, &[(name, text.into())]).unwrap_err();
            assert_eq!(refused.problem().code, "bigip.units.field", "{name}");
        }
        assert_eq!(held(), before);
    }
}

/// The WAF service keeps a backslash as it is.
#[test]
fn a_text_goes_to_the_service_as_it_is() {
    for (carrier, device, adaptor) in carriers() {
        let text = r"a\?b \\ c\d";
        let commit = || commit(&adaptor, &[("description", text.into())]).unwrap();
        assert!(commit().is_committed());
        let held = device.state().waf.by_id[ID].fields["description"].clone();
        assert_eq!(held, text, "{carrier}");
        assert_eq!(facts(&device, &adaptor)["description"], text);
        let applies = device.state().waf.applies;
        commit();
        assert_eq!(device.state().waf.applies, applies, "{carrier}");
    }
}

#[test]
fn a_text_that_is_no_country_code_is_not_sent() {
    for (carrier, device, adaptor) in carriers() {
        for code in ["NOR", "nz", "New Zealand", "N", ""] {
            let country = policy().part("asm/policy/disallowed-geolocation", code);
            let no_fields: [(String, Value); 0] = [];
            let mut tx = adaptor.device("east-a").unwrap().transaction(None);
            tx.add(&country, no_fields);
            assert!(tx.commit(&Call::new()).is_err(), "{carrier} {code}");
        }
        let held = &device.state().waf.by_id[ID].parts;
        assert!(!held.contains_key("disallowed-geolocations"), "{carrier}");
    }
}

#[test]
fn a_revert_gives_the_patterns_of_data_guard_back() {
    for (carrier, device, adaptor) in carriers() {
        let held = || device.state().waf.by_id[ID].fields["data-guard"].clone();
        let (on, list) = (
            "data-guard-custom-patterns",
            "data-guard-custom-pattern-list",
        );
        let shown = "data-guard-last-custom-characters-to-expose";
        let refused = commit(&adaptor, &[(list, "a".into())]).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.units.field");
        assert!(refused.problem().message.contains(on), "{refused:?}");

        let patterns = [r"\d{4}-\d{4}", r"id=\?(\w+) x"];
        let fields = [
            (on, true.into()),
            (list, patterns.join("\n").as_str().into()),
            (shown, 2.into()),
            ("data-guard-enforcement-urls", "/a\n/b*".into()),
        ];
        assert!(commit(&adaptor, &fields).unwrap().is_committed());
        let before = held();
        assert_eq!(before["customPatternsList"], json!(patterns), "{carrier}");
        assert_eq!(before["enforcementUrls"], json!(["/a", "/b*"]));

        let outcome = commit(&adaptor, &[(on, false.into())]).unwrap();
        assert!(outcome.is_committed());
        assert_eq!(held().get("customPatternsList"), None);
        revert(&outcome);
        assert_eq!(held(), before, "{carrier}");
    }
}

#[test]
fn the_default_protection_changes_and_keeps_its_other_values() {
    for (carrier, device, adaptor) in carriers() {
        let held = || {
            let state = device.state();
            state.waf.by_id[ID].parts["brute-force-attack-preventions"][0].clone()
        };
        let before = held();
        let default = policy().part("asm/policy/brute-force", "default");
        let outcome = change(&adaptor, |tx| {
            tx.set(&default, &["failed-login-attempts-rate"], 50.into());
        })
        .unwrap();
        let criteria = json!({"action": "alarm", "failedLoginAttemptsRateReached": 50});
        assert_eq!(held()["detectionCriteria"], criteria, "{carrier}");
        assert_eq!(held()["measurementPeriod"], 900);
        revert(&outcome);
        assert_eq!(held(), before, "{carrier}");

        let refused = change(&adaptor, |tx| tx.delete(&default)).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.units.field");
        assert_eq!(held(), before);
    }
}

#[test]
fn a_login_page_needs_a_url_of_the_policy() {
    for (carrier, device, adaptor) in carriers() {
        let page = policy().part("asm/policy/login-page", "https:/missing");
        let kind: (String, Value) = ("authentication-type".into(), "form".into());
        let mut tx = adaptor.device("east-a").unwrap().transaction(None);
        tx.add(&page, [kind]);
        let refused = tx.commit(&Call::new()).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.waf.part", "{carrier}");
        assert!(
            !device.state().waf.by_id[ID]
                .parts
                .contains_key("login-pages")
        );
    }
}

/// A build that does not give each setting, so the read asks the next driver.
fn older(name: &str) -> Device {
    let device = Device::default();
    device.add_waf_policy_at(
        ID,
        name,
        &json!({"enforcementMode": "blocking", "active": true}),
    );
    let urls = vec![json!({"id": "u1", "name": "/a", "protocol": "http", "isAllowed": true})];
    let mut state = device.state();
    let parts = &mut state.waf.by_id.get_mut(ID).unwrap().parts;
    parts.insert("urls".into(), urls);
    drop(state);
    device
}

fn rest(device: &Device) -> Driver {
    RestDriver::new(Connection::exchange(device.clone())).into()
}

fn tmsh(device: &Device) -> Driver {
    TmshDriver::new(Connection::tmsh(device.clone())).into()
}

/// tmsh does not find a policy outside `/Common` with `all-properties` (WB-077).
#[test]
fn a_policy_in_any_partition_is_there_with_each_order_of_the_drivers() -> Result<(), Error> {
    for name in ["/Common/wp", POLICY] {
        let device = older(name);
        let key = ObjectRef::new("asm/policy", name);
        let missing = ObjectRef::new("asm/policy", "/P/missing");
        let read = |drivers: Vec<Driver>| {
            let adaptor = blocking::Adaptor::open(
                [("east-a", Driver::from(drivers))],
                Providers::in_memory(),
            )?;
            adaptor
                .device("east-a")?
                .load(&Call::new(), Read::keys([key.clone(), missing.clone()]))
        };
        let alone = read(vec![rest(&device)])?;
        let alone = alone.observation(&key).unwrap();
        assert!(alone.fields.values().any(|state| !state.is_read()));
        assert_eq!(alone.parts.len(), 1);
        for drivers in [
            vec![rest(&device), tmsh(&device)],
            vec![tmsh(&device), rest(&device)],
            vec![tmsh(&device)],
        ] {
            let count = drivers.len();
            let view = read(drivers)?;
            let found = view.observation(&key).unwrap();
            assert_eq!(found.presence, Presence::Present);
            for (field, state) in alone.fields.iter().filter(|(_, state)| state.is_read()) {
                let now = found.field(field);
                assert!(
                    if count == 1 {
                        !now.is_read() || now.same_value(state)
                    } else {
                        now.same_value(state)
                    },
                    "{name} {field}: {now:?} {state:?}"
                );
            }
            let parts = if count == 1 { 0 } else { alone.parts.len() };
            assert_eq!(found.parts.len(), parts);
            let absent = view.observation(&missing).unwrap();
            assert_eq!(absent.presence, Presence::Absent, "{count}");
        }

        for drivers in [vec![rest(&device), tmsh(&device)], vec![tmsh(&device)]] {
            let adaptor = blocking::Adaptor::open(
                [("east-a", Driver::from(drivers))],
                Providers::in_memory(),
            )?;
            let east = adaptor.device("east-a")?;
            let all = east.load(&Call::new(), Read::kind("asm/policy"))?;
            assert!(all.observation(&key).is_some(), "{name}");
        }
        let both = Driver::from([rest(&device), tmsh(&device)]);
        let adaptor = blocking::Adaptor::open([("east-a", both)], Providers::in_memory())?;
        let mut tx = adaptor.device("east-a")?.transaction(None);
        tx.set(&key, &["enforcement-mode"], "blocking".into());
        tx.load(&Call::new())?;
        assert!(tx.preview().is_ready(), "{:?}", tx.preview().blockers);
        assert_eq!(tx.preview().to_json()["units"], json!([]));
    }
    Ok(())
}

/// tmsh does not give the parts of a policy, so it does not show that one is absent.
#[test]
fn a_part_that_tmsh_does_not_give_is_not_known() -> Result<(), Error> {
    let device = older(POLICY);
    let adaptor = blocking::Adaptor::open([("east-a", tmsh(&device))], Providers::in_memory())?;
    for (kind, ..) in parts() {
        // The URL is on the device, and no other part is.
        let part = policy().part(kind, "http:/a");
        let blockers = |edit: &dyn Fn(&mut blocking::Transaction)| -> Result<_, Error> {
            let mut tx = adaptor.device("east-a")?.transaction(None);
            edit(&mut tx);
            tx.load(&Call::new())?;
            Ok(tx.check())
        };
        for found in [
            blockers(&|tx| tx.delete(&part))?,
            blockers(&|tx| tx.add(&part, []))?,
            blockers(&|tx| tx.set(&policy(), &["urls", "http:/a", "is-allowed"], false.into()))?,
        ] {
            let codes: Vec<_> = found.iter().map(|problem| &*problem.code).collect();
            assert_eq!(codes, ["bigip.preview.incomplete-baseline"], "{found:?}");
            assert!(found[0].message.contains("read"), "{found:?}");
        }
    }
    Ok(())
}

/// The first driver has answered, so a failure of the next leaves only the extra
/// fields unread.
#[test]
fn a_refusal_of_the_next_driver_does_not_hide_the_policy() -> Result<(), Error> {
    let device = older(POLICY);
    let open = Driver::from([rest(&device), tmsh(&device)]);
    let adaptor = blocking::Adaptor::open([("east-a", open)], Providers::in_memory())?;
    let load = || {
        adaptor
            .device("east-a")?
            .load(&Call::new(), Read::keys([policy()]))
    };
    device.fault_at(
        "TMSH",
        "list asm policy",
        Point::Reply(1, "Syntax Error: no such module"),
    );
    let view = load()?;
    let found = view.observation(&policy()).unwrap();
    assert_eq!(found.presence, Presence::Present);
    let unread: Vec<_> = found
        .fields
        .values()
        .filter(|state| !state.is_read())
        .collect();
    assert_ne!(unread.len(), 0);
    for state in unread {
        let FieldState::Unread(UnreadReason::Failed(why)) = state else {
            panic!("{state:?}");
        };
        assert!(
            why.contains("tmsh driver") && why.contains("no such module"),
            "{why}"
        );
    }
    Ok(())
}

/// A build without one kind of part answers its page with 404. The policy is there,
/// and only that list is unread.
#[test]
fn a_missing_kind_of_part_does_not_make_the_policy_absent() -> Result<(), Error> {
    let texts = ["", "Public URI path not registered"];
    let cases = texts.map(|text| carriers().into_iter().map(move |carrier| (carrier, text)));
    for ((route, device, adaptor), text) in cases.into_iter().flatten() {
        let east = adaptor.device("east-a")?;
        for _ in 0..2 {
            device.fault_at("GET", "/wpid/host-names", Point::Reply(404, text));
        }
        let view = east.load(&Call::new(), Read::key(policy()))?;
        let found = view.observation(&policy()).unwrap();
        assert_eq!(found.presence, Presence::Present, "{route}");
        assert!(!found.fields["host-names"].is_read(), "{route}");
        assert!(found.fields["urls"].is_read(), "{route}");
        device.clear_faults();

        // An entry of the list that was not read is not known.
        for _ in 0..2 {
            device.fault_at("GET", "/wpid/host-names", Point::Reply(404, text));
        }
        let mut tx = east.transaction(None);
        let kind = Kind::new("asm/policy/host-name");
        tx.delete(&policy().part(kind, "shop.example"));
        tx.load(&Call::new())?;
        let codes: Vec<_> = tx.check().into_iter().map(|problem| problem.code).collect();
        assert_eq!(codes, ["bigip.preview.incomplete-baseline"], "{route}");
        device.clear_faults();
        let view = east.load(&Call::new(), Read::key(policy()))?;
        let found = view.observation(&policy()).unwrap();
        assert!(found.fields["host-names"].is_read(), "{route}");
    }
    Ok(())
}

/// The entry of a collection that the check finds.
fn entry(device: &Device, route: &str, field: &str, value: &str) -> serde_json::Value {
    let state = device.state();
    let items = &state.waf.by_id[ID].parts[route];
    let found = items.iter().find(|item| item[field] == *value);
    found.cloned().unwrap_or_default()
}

#[test]
fn a_table_goes_to_the_service_in_its_own_form() {
    for (carrier, device, adaptor) in carriers() {
        let login = policy().part("asm/policy/url", "https:/login");
        let set = |name: &str, text: &str| {
            change(&adaptor, |tx| tx.set(&login, &[name], text.into())).map(|_| ())
        };
        set(
            "content-profiles",
            "Content-Type *json* json two disabled\n* * form-data - disabled",
        )
        .unwrap();
        let rows = entry(&device, "urls", "id", "u0")["urlContentProfiles"].clone();
        assert_eq!(
            rows[0]["contentProfileReference"]["name"], "two",
            "{carrier}"
        );
        assert_eq!(
            (&rows[0]["headerOrder"], &rows[1]["headerOrder"]),
            (&json!("1"), &json!("default"))
        );
        assert_eq!(rows[1].get("contentProfileReference"), None);

        set("dynamic-flows", "<a%20href=%22 /c[0-9]+ %22").unwrap();
        let flows = entry(&device, "urls", "id", "u0")["dynamicFlows"].clone();
        let flow = json!({"prefix": "<a href=\"", "regexp": "/c[0-9]+", "suffix": "\""});
        assert_eq!(flows, json!([flow]), "{carrier}");

        for (name, text) in [
            // The default is not the last line, or is not there.
            (
                "content-profiles",
                "* * form-data - disabled\nA b json two disabled",
            ),
            ("content-profiles", "A b json two disabled"),
            // A type needs its profile, or has none.
            ("content-profiles", "* * json - disabled"),
            ("content-profiles", "* * form-data two disabled"),
            ("dynamic-flows", "one two"),
            ("dynamic-flows", "one  two three"),
        ] {
            let refused = set(name, text).unwrap_err();
            assert_eq!(refused.problem().code, "bigip.units.field", "{text}");
        }
    }
}

/// The service answers 200 to a setting whose switch is off, and drops it.
#[test]
fn a_switch_of_a_part_removes_its_settings_and_a_revert_gives_them_back() {
    for (carrier, device, adaptor) in carriers() {
        let url = policy().part("asm/policy/url", "https:/login");
        let held = || entry(&device, "urls", "id", "u0");
        let mode = "cors-enforcement-mode";
        let commit = |fields: &[(&str, Value)]| {
            change(&adaptor, |tx| {
                for (name, value) in fields {
                    tx.set(&url, &[name], value.clone());
                }
            })
        };
        let methods = [
            ("cors-check-allowed-methods", Value::from(true)),
            ("cors-allowed-methods", "GET\nPOST".into()),
        ];
        let refused = commit(&methods).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.units.field");
        assert!(refused.problem().message.contains(mode), "{refused:?}");

        let mut fields = methods.to_vec();
        fields.push((mode, "replace-headers".into()));
        commit(&fields).unwrap();
        let before = held();
        let name = "html5CrossOriginRequestsEnforcement";
        assert_eq!(
            before[name]["crossDomainAllowedMethod"][1]["methodName"],
            "POST"
        );
        // The other values of the group stay.
        assert_eq!(before[name]["checkMaximumAge"], false);

        let off = commit(&[(mode, "enforce".into())]).unwrap();
        assert_eq!(
            held()[name].get("crossDomainAllowedMethod"),
            None,
            "{carrier}"
        );
        revert(&off);
        assert_eq!(held(), before, "{carrier}");

        let both = [(mode, "disabled".into()), methods[1].clone()];
        let refused = commit(&both).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.preview.path");
    }
}

#[test]
fn the_delete_of_a_url_shows_what_the_service_deletes_with_it() {
    for (carrier, device, adaptor) in carriers() {
        let part = |kind: &str, name: &str| policy().part(kind, name);
        let from = part("asm/policy/url", "https:/from");
        let page = part("asm/policy/login-page", "https:/from");
        let parameter = part("asm/policy/url-parameter", "https:/from user");
        let of_flow = part(
            "asm/policy/flow-parameter",
            "https:/from https:/to GET user",
        );
        change(&adaptor, |tx| {
            tx.add(&page, [("authentication-type".to_owned(), "form".into())]);
            tx.add(&parameter, []);
            tx.add(&of_flow, []);
            tx.set(
                &policy(),
                &["logout-urls"],
                "https:/from - -\nhttps:/to bye -".into(),
            );
        })
        .unwrap();

        let mut tx = adaptor.device("east-a").unwrap().transaction(None);
        tx.delete(&from);
        tx.load(&Call::new()).unwrap();
        let told: Vec<_> = tx
            .preview()
            .irreversible
            .iter()
            .map(|p| p.message.clone())
            .collect();
        for what in [&page, &parameter, &of_flow] {
            let what = what.to_string();
            assert!(
                told.iter().any(|text| text.contains(&what)),
                "{what}: {told:?}"
            );
        }
        assert!(told.iter().any(|text| text.contains("logout-urls")));

        // The order of the edits is not the order of the requests.
        change(&adaptor, |tx| {
            tx.delete(&from);
            tx.delete(&page);
        })
        .unwrap();
        let state = device.state();
        let held = &state.waf.by_id[ID];
        for route in ["login-pages", "flows"] {
            assert_eq!(held.parts[route], [json!(null); 0], "{carrier} {route}");
        }
        assert_eq!(held.parts["parameters"].len(), 1);
        let pages = &held.fields["login-enforcement"]["logoutUrls"];
        assert_eq!(pages.as_array().unwrap().len(), 1, "{carrier}");
        assert_eq!(pages[0]["urlReference"]["name"], "/to");
    }
}

#[test]
fn a_change_that_the_service_would_drop_is_not_sent() {
    for (carrier, device, adaptor) in carriers() {
        let state = |device: &Device| {
            let held = &device.state().waf.by_id[ID];
            (held.fields.clone(), held.parts.clone())
        };
        let category = "ip-intelligence-categories";
        let all = "Spam%20Sources true true\nTor%20Proxies false false";
        commit(
            &adaptor,
            &[("ip-intelligence", true.into()), (category, all.into())],
        )
        .unwrap();
        let before = state(&device);

        let new = policy().part("asm/policy/url", "https:/new");
        let of_new = policy().part("asm/policy/login-page", "https:/new");
        let login = policy().part("asm/policy/brute-force", "https:/login");
        let every = ("for-all-login-pages".to_owned(), Value::from(true));
        let make = |kind: &str, name: &str| policy().part(kind, name);
        let refuse = |edit: &dyn Fn(&mut blocking::Transaction)| {
            let refused = change(&adaptor, |tx| edit(tx)).unwrap_err();
            assert_eq!(refused.problem().code, "bigip.units.field", "{carrier}");
            refused.problem().message.clone()
        };
        // One request cannot name a URL that it makes.
        let why = refuse(&|tx| {
            tx.add(&new, []);
            tx.add(&of_new, []);
        });
        assert!(why.contains("https:/new"), "{why}");
        refuse(&|tx| tx.add(&login, [every.clone()]));
        // The service would keep the category as it is.
        let why = refuse(&|tx| tx.set(&policy(), &[category], "Spam%20Sources true true".into()));
        assert!(why.contains("Tor%20Proxies"), "{why}");
        for (kind, name) in [
            ("asm/policy/response-page", "mobile"),
            ("asm/policy/section", "urls"),
            ("asm/policy/ip-exception", "192.0.2.1"),
            ("asm/policy/ip-exception", "192.0.2.1/ffff::"),
            ("asm/policy/ip-exception", "2001:DB8::1/ffff::"),
        ] {
            refuse(&|tx| tx.add(&make(kind, name), []));
        }
        refuse(&|tx| tx.delete(&make("asm/policy/response-page", "ajax")));
        assert_eq!(state(&device), before, "{carrier}");
    }
}

/// The service would refuse the name as a protocol after the first unit.
#[test]
fn a_url_without_its_protocol_is_refused_before_a_write() {
    for (carrier, device, adaptor) in carriers() {
        let state = |device: &Device| {
            let held = &device.state().waf.by_id[ID];
            (held.fields.clone(), held.parts.clone())
        };
        let before = state(&device);
        for name in ["/c6one", "c6one"] {
            let refused = change(&adaptor, |tx| {
                tx.set(&policy(), &["description"], "new".into());
                tx.add(&policy().part("asm/policy/url", name), []);
            })
            .unwrap_err();
            assert_eq!(refused.problem().code, "bigip.preview.path", "{carrier}");
            let why = &refused.problem().message;
            assert!(why.contains("http:/path or https:/path"), "{why}");
        }
        assert_eq!(state(&device), before, "{carrier}");
    }
}

/// The service sets a limit back to its default in a change without it.
#[test]
fn a_check_with_a_limit_needs_it() {
    for (carrier, _device, adaptor) in carriers() {
        let service = policy().part("asm/policy/microservice", "svc.example:/api/*");
        change(&adaptor, |tx| {
            tx.add(&service, [("host-name-type".to_owned(), "explicit".into())]);
        })
        .unwrap();
        let set = |name: &str, text: &str| {
            change(&adaptor, |tx| tx.set(&service, &[name], text.into())).map(|_| ())
        };
        let (http, evasion) = ("http-protocol-overrides", "evasion-overrides");
        let params = "Check%20maximum%20number%20of%20parameters";
        set(http, &format!("{params} true false maxParams=123")).unwrap();
        set(evasion, "Trailing%20slash true false -").unwrap();
        for (name, line) in [
            (http, format!("{params} false false -")),
            (http, format!("{params} false false maxHeaders=10")),
            (http, format!("{params} false false maxParams=many")),
            (evasion, "Multiple%20decoding true true -".into()),
            (
                evasion,
                "Trailing%20slash true true maxDecodingPasses=3".into(),
            ),
        ] {
            let refused = set(name, &line).unwrap_err();
            assert_eq!(refused.problem().code, "bigip.units.field", "{carrier}");
            let why = &refused.problem().message;
            assert!(why.contains("limit"), "{line}: {why}");
        }
    }
}

#[test]
fn an_access_profile_has_only_what_the_service_takes() {
    const RSA: &str = "%22kty%22:%22RSA%22";
    const CHAIN: &str = "%22x5c%22:[%22QQ==%22]";
    let file = |keys: &str| format!("a.json {{%22keys%22:[{keys}]}}");
    for (carrier, _device, adaptor) in carriers() {
        let profile = policy().part("asm/policy/access-profile", "jwt");
        let fields = |place: &str, name: &str, files: String| -> Vec<(String, Value)> {
            vec![
                ("location-in".into(), place.into()),
                ("location-name".into(), name.into()),
                ("key-files".into(), Value::Text(files.into())),
            ]
        };
        let good = || file(&format!("{{{RSA},{CHAIN}}}"));
        let refuse = |edit: &dyn Fn(&mut blocking::Transaction), part: &str| {
            let refused = change(&adaptor, |tx| edit(tx)).unwrap_err();
            assert_eq!(refused.problem().code, "bigip.units.field", "{carrier}");
            let why = &refused.problem().message;
            assert!(why.contains(part), "{why}");
        };
        for (place, name, files, part) in [
            ("header", "Authorization", good(), "authorization"),
            ("cookie", "authorization", good(), "header or query"),
            ("query", "token", "a.json {}".into(), "list of keys"),
            ("query", "token", "a.json no".into(), "JSON"),
            ("query", "token", file(&format!("{{{CHAIN}}}")), "RSA"),
            ("query", "token", file(&format!("{{{RSA}}}")), "x5c"),
            (
                "query",
                "token",
                file(&format!("{{{RSA},{CHAIN},%22alg%22:%22PS256%22}}")),
                "RS256",
            ),
        ] {
            refuse(
                &|tx| tx.add(&profile, fields(place, name, files.clone())),
                part,
            );
        }
        change(&adaptor, |tx| {
            tx.add(&profile, fields("query", "token", good()));
        })
        .unwrap();
        // The name that the profile has already does not fit a header.
        refuse(
            &|tx| tx.set(&profile, &["location-in"], "header".into()),
            "authorization",
        );
        refuse(
            &|tx| {
                tx.set(
                    &profile,
                    &["key-files"],
                    file("{%22kty%22:%22EC%22}").as_str().into(),
                );
            },
            "RSA",
        );
        let moved = change(&adaptor, |tx| {
            tx.set(&profile, &["location-in"], "header".into());
            tx.set(&profile, &["location-name"], "authorization".into());
        })
        .unwrap();
        revert(&moved);
    }
}

/// A policy without a child state is a parent, and has no comment.
#[test]
fn only_the_section_of_a_child_has_a_comment() {
    for (carrier, device, adaptor) in carriers() {
        let section = policy().part("asm/policy/section", "data-guard");
        let comment = || change(&adaptor, |tx| tx.set(&section, &["comment"], "why".into()));
        comment().unwrap();
        {
            let mut state = device.state();
            let parts = &mut state.waf.by_id.get_mut(ID).unwrap().parts;
            let fields = parts.get_mut("sections").unwrap()[0]
                .as_object_mut()
                .unwrap();
            fields.remove("childInheritanceStatus");
            fields.remove("comment");
        }
        let refused = comment().unwrap_err();
        assert_eq!(refused.problem().code, "bigip.units.field", "{carrier}");
    }
}

#[test]
fn the_headers_of_a_response_page_have_line_feeds_in_the_model() {
    for (carrier, device, adaptor) in carriers() {
        let page = policy().part("asm/policy/response-page", "default");
        let content = "<a href=\"/\">back</a>\n<%TS.request.ID()%>";
        let outcome = change(&adaptor, |tx| {
            tx.set(&page, &["action"], "custom".into());
            tx.set(
                &page,
                &["header"],
                "HTTP/1.1 200 OK\nPragma: no-cache".into(),
            );
            tx.set(&page, &["content"], content.into());
        })
        .unwrap();
        let held = || entry(&device, "response-pages", "id", "r1");
        assert_eq!(
            held()["responseHeader"],
            "HTTP/1.1 200 OK\r\nPragma: no-cache"
        );
        assert_eq!(held()["responseContent"], content, "{carrier}");
        revert(&outcome);
        assert_eq!(held()["responseActionType"], "default", "{carrier}");
        let header = entry(&device, "response-pages", "id", "r1")
            .get("responseHeader")
            .cloned();
        assert_eq!(header, None);
    }
}

/// Each writable field of an object.
fn values_of(adaptor: &blocking::Adaptor, key: &ObjectRef) -> BTreeMap<String, String> {
    let view = adaptor.device("east-a").unwrap();
    let view = view.load(&Call::new(), std::slice::from_ref(key)).unwrap();
    let found = view.observation(key).expect("a reading");
    let given = found.fields.iter().filter_map(|(name, state)| {
        let value = state.value()?;
        Some((name.to_string(), value.to_string()))
    });
    given.collect()
}

#[test]
fn a_signature_and_a_signature_set_change_and_come_back() {
    for (carrier, device, adaptor) in carriers() {
        let signature = |name: &str| ObjectRef::new("asm/signatures", name);
        let sets = [
            (
                "By filter (High/Medium)",
                vec![("type", "filter-based".into())],
            ),
            ("By hand", vec![("type", "manual".into())]),
        ];
        let sets = sets.map(|(name, on)| (ObjectRef::new("asm/signature-sets", name), on));
        let applies = device.state().waf.applies;
        let all = [(signature("one word"), vec![]), (signature("two"), vec![])];
        for (key, on) in all.into_iter().chain(sets) {
            assert!(values_of(&adaptor, &key).is_empty(), "{key}");
            let mut fields: Vec<(String, Value)> =
                settings(&key.kind, &on, 0).into_iter().collect();
            fields.extend(
                on.iter()
                    .map(|(name, value)| ((*name).to_owned(), value.clone())),
            );
            let given: Vec<String> = fields.iter().map(|(name, _)| name.clone()).collect();
            change(&adaptor, |tx| tx.add(&key, fields)).unwrap();
            let made = values_of(&adaptor, &key);
            for name in given {
                assert!(made.contains_key(&name), "{carrier} {key} {name}");
            }
            assert_eq!(made["user-defined"], "true");

            // The device sorts nothing here, and the second values name each entity.
            let second = settings(&key.kind, &on, 1);
            let changed = change(&adaptor, |tx| {
                for (name, value) in &second {
                    if name != "signatures" {
                        tx.set(&key, &[name], value.clone());
                    }
                }
            })
            .unwrap();
            assert_ne!(values_of(&adaptor, &key), made, "{key}");
            revert(&changed);
            assert_eq!(values_of(&adaptor, &key), made, "{carrier} {key}");

            let deleted = change(&adaptor, |tx| tx.delete(&key)).unwrap();
            assert!(values_of(&adaptor, &key).is_empty());
            revert(&deleted);
            assert_eq!(values_of(&adaptor, &key), made, "{carrier} {key}");
        }
        // They belong to no policy, so there is nothing to apply.
        assert_eq!(device.state().waf.applies, applies);

        let kind = Read::kind("asm/signature-sets");
        let view = adaptor.device("east-a").unwrap();
        let view = view.load(&Call::new(), kind).unwrap();
        assert!(
            view.observation(&ObjectRef::new("asm/signature-sets", "By hand"))
                .is_some()
        );

        let refused = change(&adaptor, |tx| {
            tx.set(&signature("two"), &["tag"], "a tag".into());
        });
        assert!(refused.is_err(), "{carrier}");
        let manual = ObjectRef::new("asm/signature-sets", "By hand");
        let refused = change(&adaptor, |tx| {
            tx.set(&manual, &["systems"], "ReactJS".into());
        });
        assert_eq!(refused.unwrap_err().problem().code, "bigip.units.field");
        let word = signature("one word");
        let keywords = values_of(&adaptor, &word)["keywords"].clone();
        assert!(
            keywords.starts_with("string-match request false"),
            "{keywords}"
        );
    }
}

/// A failed task keeps a new signature, so it goes alone, and the set that names it
/// goes in a later transaction.
#[test]
fn a_signature_goes_in_a_transaction_of_its_own() {
    for (carrier, device, adaptor) in carriers() {
        let signature = ObjectRef::new("asm/signatures", "a new one");
        let set = ObjectRef::new("asm/signature-sets", "a new set");
        let fields: Vec<(String, Value)> = settings(&signature.kind, &[], 0).into_iter().collect();
        let handle = adaptor.device("east-a").unwrap();
        let manual = || {
            [
                ("type".to_owned(), Value::from("manual")),
                ("signatures".to_owned(), "a new one".into()),
            ]
        };
        let add = |tx: &mut blocking::Transaction| {
            tx.add(&set, manual());
            tx.add(&signature, fields.clone());
        };
        let bulk = |(method, path): &&(String, String)| method == "POST" && path.contains("/bulk");
        let tasks = || device.state().log.iter().filter(bulk).count();
        let refusals: [&dyn Fn(&mut blocking::Transaction); 2] = [&add, &|tx| {
            tx.add(&signature, fields.clone());
            tx.set(&policy(), &["description"], "with a signature".into());
        }];
        for edit in refusals {
            let mut tx = handle.transaction(None);
            edit(&mut tx);
            tx.accept_ordered();
            let refused = tx.commit(&Call::new()).unwrap_err();
            assert_eq!(refused.problem().code, "bigip.transaction.switch");
            assert_eq!(tasks(), 0, "{carrier}");
        }
        let mut tx = handle.transaction(None);
        tx.add(&signature, fields.clone());
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.units[0].guarantee, "per-step");
        assert!(tx.commit(&Call::new()).unwrap().is_committed());
        let outcome = change(&adaptor, |tx| {
            tx.add(&set, manual());
        });
        assert!(outcome.is_ok(), "{carrier}");
        assert_eq!(values_of(&adaptor, &set)["signatures"], "a new one");
    }
}

/// The service has no form that clears these, so a program accepts that first.
#[test]
fn a_reference_that_the_service_does_not_clear_has_no_inverse() {
    for (carrier, device, adaptor) in carriers() {
        let url = policy().part("asm/policy/url", "https:/from");
        let handle = adaptor.device("east-a").unwrap();
        let mut tx = handle.transaction(None);
        tx.set(&url, &["access-profile"], "jwt1".into());
        let refused = tx.commit(&Call::new()).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.qualify.irreversible");
        tx.accept_irreversible();
        assert!(tx.commit(&Call::new()).unwrap().is_committed(), "{carrier}");
        let refused = change(&adaptor, |tx| tx.clear(&url, &["access-profile"]));
        assert_eq!(refused.unwrap_err().problem().code, "bigip.units.field");

        // The switch clears this one, so a revert needs no more.
        let chat = policy().part("asm/policy/websocket-url", "wss:/chat");
        change(&adaptor, |tx| tx.add(&chat, [])).unwrap();
        let mut tx = handle.transaction(None);
        tx.set(&chat, &["allow-json-message"], true.into());
        tx.set(&chat, &["json-profile"], "two".into());
        let outcome = tx.commit(&Call::new()).unwrap();
        revert(&outcome);
        let state = device.state();
        let chat = &state.waf.by_id[ID].parts["websocket-urls"][0];
        assert!(chat.get("jsonProfileReference").is_none(), "{chat}");
    }
}

/// The service answers 200 to such a change, and keeps the old value.
#[test]
fn a_field_of_the_create_does_not_change_later() {
    for (carrier, device, adaptor) in carriers() {
        let url = policy().part("asm/policy/url", "https:/fixed");
        let handle = adaptor.device("east-a").unwrap();
        let mut tx = handle.transaction(None);
        // The clear of a value that is the default already changes nothing.
        let from = policy().part("asm/policy/url", "https:/from");
        let mut same = handle.transaction(None);
        same.clear(&from, &["is-allowed"]);
        same.load(&Call::new()).unwrap();
        let preview = same.preview();
        assert!(preview.units.is_empty() && preview.blockers.is_empty());
        tx.add(&url, [("is-allowed".to_owned(), Value::Flag(false))]);
        assert!(tx.commit(&Call::new()).unwrap().is_committed(), "{carrier}");
        let bulk = |(method, path): &&(String, String)| method == "POST" && path.contains("/bulk");
        let sent = device.state().log.iter().filter(bulk).count();
        let edits: [&dyn Fn(&mut blocking::Transaction); 2] = [
            &|tx| tx.set(&url, &["is-allowed"], Value::Flag(true)),
            &|tx| tx.clear(&url, &["is-allowed"]),
        ];
        for edit in edits {
            let mut tx = handle.transaction(None);
            edit(&mut tx);
            let refused = tx.commit(&Call::new()).unwrap_err();
            assert_eq!(refused.problem().code, "bigip.units.field", "{carrier}");
            assert!(refused.problem().message.contains("is-allowed"));
            tx.load(&Call::new()).unwrap();
            assert_eq!(
                tx.preview().blockers.len(),
                1,
                "{:?}",
                tx.preview().blockers
            );
        }
        assert_eq!(device.state().log.iter().filter(bulk).count(), sent);
    }
}

#[test]
fn a_new_xml_profile_comes_back_and_one_with_other_limits_needs_a_consent() {
    let new = json!({"maximumAttributesPerElement": 16, "allowCDATA": false,
        "maximumDocumentDepth": 32, "maximumAttributeValueLength": 1024,
        "maximumChildrenPerElement": 1024, "maximumDocumentSize": 1_024_000,
        "tolerateNumericNames": false, "maximumElements": 65536,
        "tolerateLeadingWhiteSpace": false, "tolerateCloseTagShorthand": false,
        "allowDTDs": false, "maximumNameLength": 256, "allowExternalReferences": false,
        "maximumNSDeclarations": 64, "maximumNamespaceLength": 256,
        "allowProcessingInstructions": true});
    let mut other = new.clone();
    other["maximumDocumentDepth"] = json!(8);
    for (carrier, device, adaptor) in carriers() {
        let profile = policy().part("asm/policy/xml-profile", "a new one");
        let made = change(&adaptor, |tx| tx.add(&profile, [])).unwrap();
        let hold = |limits: &serde_json::Value| {
            let mut state = device.state();
            let parts = &mut state.waf.by_id.get_mut(ID).unwrap().parts;
            let all = parts.get_mut("xml-profiles").unwrap();
            let held = all.iter_mut().find(|item| item["name"] == "a new one");
            held.unwrap()["defenseAttributes"] = limits.clone();
        };
        let consent = |limits| {
            hold(limits);
            let mut tx = adaptor.device("east-a").unwrap().transaction(None);
            tx.delete(&profile);
            tx.load(&Call::new()).unwrap();
            !tx.preview().irreversible.is_empty()
        };
        assert!(consent(&other), "{carrier}");
        assert!(!consent(&new), "{carrier}");
        revert(&made);
    }
}

/// The shell carries only the WAF routes, so the folder of a policy that is gone
/// comes from tmsh.
#[test]
fn a_recovery_reads_the_folder_of_a_policy_on_each_carrier() {
    let call = Call::new();
    for (carrier, device, adaptor) in carriers() {
        let mut tx = adaptor.device("east-a").unwrap().transaction(None);
        tx.set(&policy(), &["description"], "changed".into());
        device.fault("POST", "/mgmt/tm/asm/tasks/bulk", true);
        device.fault("GET", "/mgmt/tm/asm/tasks/bulk", false);
        let sent = tx.commit(&call);
        assert!(
            matches!(sent, Err(Error::InDoubt(_))),
            "{carrier}: {sent:?}"
        );
        {
            let mut state = device.state();
            for task in state.bulk_tasks.values_mut() {
                task["status"] = json!("FAILURE");
            }
            state.waf.by_id.clear();
        }
        let runs = adaptor.recover(&call).unwrap();
        assert_eq!(runs.len(), 1, "{carrier}");
        assert_eq!(runs[0].state, "in-doubt", "{carrier}");
        let cause = runs[0].cause.as_ref().unwrap();
        assert_eq!(cause.code, "bigip.waf.bulk-unknown", "{carrier}: {cause:?}");
    }
}

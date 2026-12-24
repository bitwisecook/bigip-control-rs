// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The types of engine documents: the check of a document, and its links.

use std::collections::BTreeSet;

use bigip_application::document::{Finding, Level, Link, Rule, Schema, Target};
use serde_json::{Value, json};

fn read(text: &str) -> Schema {
    Schema::parse(text).unwrap()
}

fn as3() -> Schema {
    read(include_str!("../../../catalogue/documents/as3.json"))
}

fn fast() -> Schema {
    read(include_str!("../../../catalogue/documents/fast.json"))
}

fn iapps() -> Schema {
    read(include_str!("../../../catalogue/documents/iapps.json"))
}

fn iapps_lx() -> Schema {
    read(include_str!("../../../catalogue/documents/iapps-lx.json"))
}

fn declarative_api() -> Schema {
    read(include_str!(
        "../../../catalogue/documents/declarative-api.json"
    ))
}

/// A small engine with names in place of pointers, as DO has.
fn names() -> Schema {
    let word =
        |word: &str| json!({"type": "word", "words": [word], "constant": word, "closed": true});
    let types = json!({
        "document": "test", "version": "1", "source": "test", "license": "MIT", "coerces": true,
        "names": {"partition": "Common", "path": true, "pointer": true},
        "root": {"type": "block", "class": "Device"},
        "classes": {
            "Device": {"type": "block", "properties": {
                "class": word("Device"),
                "result": {"type": "text", "read_only": true},
                "Common": {"type": "block", "class": "Tenant"},
            }},
            "Tenant": {"type": "block", "properties": {"class": word("Tenant")},
                "others": {"type": "block", "by": "class",
                    "classes": {"VLAN": "VLAN", "SelfIp": "SelfIp", "SnmpCommunity": "SnmpCommunity"}},
            },
            "VLAN": {"type": "block", "properties": {
                "class": word("VLAN"), "tag": {"type": "integer", "minimum": 1, "maximum": 4094}}},
            "SelfIp": {"type": "block", "required": ["address"], "properties": {
                "class": word("SelfIp"),
                "address": {"type": "address", "prefix": "optional", "route_domain": true},
                "trafficGroup": {"type": "word", "words": ["traffic-group-1"]},
                "peers": {"type": "list", "of":
                    {"type": "block", "properties": {"name": {"type": "text"}}}},
                "peer": {"type": "text", "link": {"within": "SelfIp.peers[].name"}},
                "vlan": {"type": "text", "link":
                    {"classes": ["VLAN"], "kinds": ["net/vlan"], "words": ["none"]}},
            }},
            "SnmpCommunity": {"type": "block", "secret_name": true, "properties": {
                "class": word("SnmpCommunity"), "ipv6": {"type": "flag"}}},
        },
    });
    Schema::parse(&types.to_string()).unwrap()
}

fn declaration(application: &Value) -> Value {
    json!({"class": "ADC", "schemaVersion": "3.50.0", "id": "one",
           "shop": {"class": "Tenant", "web": application}})
}

fn shown(found: &[Finding]) -> Vec<String> {
    found.iter().map(ToString::to_string).collect()
}

fn link<'a>(links: &'a [Link], end: &str) -> &'a Target {
    let found = links.iter().find(|link| link.path.ends_with(end));
    &found.unwrap_or_else(|| panic!("no link {end}")).target
}

fn in_document(path: &str, class: &str) -> Target {
    Target::Document {
        path: path.into(),
        class: Some(class.into()),
        expected: true,
    }
}

fn shop() -> Value {
    declaration(&json!({
        "class": "Application", "template": "https",
        "serviceMain": {"class": "Service_HTTPS", "virtualAddresses": ["192.0.2.10"],
                        "pool": "backend", "serverTLS": "tls", "persistenceMethods": ["cookie"],
                        "allowVlans": [{"bigip": "/Common/external"}]},
        "backend": {"class": "Pool", "monitors": ["http", {"use": "check"}],
                    "members": [{"servicePort": 8080, "serverAddresses": ["192.0.2.21%5"]}]},
        "check": {"class": "Monitor", "monitorType": "http", "send": "GET / HTTP/1.0"},
        "tls": {"class": "TLS_Server", "certificates": [{"certificate": "/@/@/cert"}]},
        "cert": {"class": "Certificate", "certificate": "text", "privateKey": "text"},
    }))
}

#[test]
fn a_declaration_goes_from_the_service_to_its_certificate() {
    let (schema, document) = (as3(), shop());
    assert_eq!(shown(&schema.check(&document)), Vec::<String>::new());
    let links = schema.links(&document);
    for (from, to, class) in [
        ("/serviceMain/pool", "backend", "Pool"),
        ("/serviceMain/serverTLS", "tls", "TLS_Server"),
        ("/0/certificate", "cert", "Certificate"),
        ("/monitors/1/use", "check", "Monitor"),
    ] {
        assert_eq!(
            link(&links, from),
            &in_document(&format!("/shop/web/{to}"), class)
        );
    }
    let vlan = Target::Device {
        path: "/Common/external".into(),
        kinds: vec!["net/vlan".into()],
    };
    assert_eq!(link(&links, "/allowVlans/0/bigip"), &vlan);
}

#[test]
fn a_request_with_the_declaration_inside_it_has_the_same_links() {
    let document = json!({"class": "AS3", "action": "deploy", "declaration": shop()});
    let to = in_document("/declaration/shop/web/cert", "Certificate");
    assert_eq!(link(&as3().links(&document), "/0/certificate"), &to);
}

#[test]
fn a_document_for_one_tenant_has_its_applications_at_the_top() {
    let document = json!({"id": "one", "schemaVersion": "3.50.0", "web": shop()["shop"]["web"]});
    let links = as3().links(&document);
    assert_eq!(
        link(&links, "/serviceMain/pool"),
        &in_document("/web/backend", "Pool")
    );
}

#[test]
fn a_pointer_starts_at_the_place_that_its_first_step_names() {
    let mut document = shop();
    let mut pool = |pointer: &str| {
        document["shop"]["web"]["serviceMain"]["pool"] = json!({"use": pointer});
        link(&as3().links(&document), "/pool/use").clone()
    };
    let backend = in_document("/shop/web/backend", "Pool");
    for pointer in [
        "backend",
        "/shop/web/backend",
        "/@/@/backend",
        "/@/web/backend#",
        "2/backend",
    ] {
        assert_eq!(pool(pointer), backend, "{pointer}");
    }
    assert_eq!(pool("absent"), Target::Missing);
    assert_eq!(pool("99/backend"), Target::Missing);
    let Target::Document { expected, .. } = pool("check") else {
        panic!("the monitor is in the document");
    };
    assert!(!expected, "a monitor is not a pool");
}

#[test]
fn only_a_wrong_type_is_an_error() {
    let document = declaration(&json!({
        "class": "Application", "template": "generic",
        "one": {"class": "Pool", "reselectTries": "three", "slowRampTime": 5000, "newProperty": 1,
                "loadBalancingMode": "new-mode", "members": [{"servicePort": 80, "serverAddresses": ["not an address"]}]},
        "two": {"class": "New_Class"},
    }));
    let found = as3().check(&document);
    let level = |level| {
        let mut own: Vec<_> = found
            .iter()
            .filter(|one| one.level() == level)
            .cloned()
            .collect();
        own.sort_by(|a, b| a.path.cmp(&b.path));
        shown(&own)
    };
    assert_eq!(
        level(Level::Warning),
        [
            "/shop/web/one/loadBalancingMode: the word is not known",
            "/shop/web/one/newProperty: the property is not known",
            "/shop/web/one/slowRampTime: the value is not in the limits",
            "/shop/web/two: the word in class is not known",
        ]
    );
    assert_eq!(
        level(Level::Error),
        [
            "/shop/web/one/members/0/serverAddresses/0: expected address",
            "/shop/web/one/reselectTries: expected integer",
        ]
    );
}

#[test]
fn a_word_selects_the_properties_of_a_variant() {
    let check = |sort: &str| {
        let monitor = json!({"class": "Monitor", "monitorType": sort, "send": "x"});
        let application = json!({"class": "Application", "template": "generic", "check": monitor});
        shown(&as3().check(&declaration(&application)))
    };
    assert_eq!(check("http"), Vec::<String>::new());
    assert_eq!(
        check("icmp"),
        ["/shop/web/check/send: the property is not known"]
    );
}

#[test]
fn a_finding_never_has_a_value_of_the_document() {
    let secret = "correct-horse";
    let document = declaration(&json!({"class": "Application", "template": secret,
        "cert": {"class": "Certificate", "passphrase": secret, "privateKey": {"text": [secret]}},
        "check": {"class": "Monitor", "monitorType": "http",
                  "passphrase": {"ciphertext": secret, "x": secret}}}));
    let found = as3().check(&document);
    assert!(found.iter().any(|one| one.level() == Level::Error));
    assert!(!format!("{found:?}{:?}", shown(&found)).contains(secret));
    assert!(!serde_json::to_string(&found).unwrap().contains(secret));

    let document = json!({"class": "Device", "Common": {"class": "Tenant",
        secret: {"class": "SnmpCommunity", "ipv6": "maybe"}}});
    assert_eq!(
        shown(&names().check(&document)),
        ["/Common/*/ipv6: expected flag"]
    );
}

#[test]
fn an_engine_with_names_finds_the_objects_of_its_partition() {
    let document = json!({"class": "Device", "result": "x", "Common": {"class": "Tenant",
        "internal": {"class": "VLAN", "tag": "10"},
        "a": {"class": "SelfIp", "address": "192.0.2.1/24", "vlan": "internal",
              "trafficGroup": "other", "peers": [{"name": "x"}, {"name": "y"}], "peer": "y"},
        "b": {"class": "SelfIp", "address": "/Common/a/address", "vlan": "/Common/internal"},
        "c": {"class": "SelfIp", "address": "192.0.2.3", "vlan": "/Common/other", "peer": "y"},
        "d": {"class": "SelfIp", "vlan": "none"},
    }});
    let schema = names();
    let found = schema.check(&document);
    assert_eq!(found.len(), 2, "{found:?}");
    for (path, rule) in [
        ("/result", Rule::ReadOnly),
        (
            "/Common/d",
            Rule::Missing {
                property: "address".into(),
            },
        ),
    ] {
        assert!(
            found.contains(&Finding {
                path: path.into(),
                rule
            }),
            "{found:?}"
        );
    }

    let links = schema.links(&document);
    let internal = in_document("/Common/internal", "VLAN");
    let other = Target::Device {
        path: "/Common/other".into(),
        kinds: vec!["net/vlan".into()],
    };
    let entry = Target::Document {
        path: "/Common/a/peers/1".into(),
        class: None,
        expected: true,
    };
    for (from, to) in [
        ("/a/vlan", internal.clone()),
        ("/b/vlan", internal),
        ("/c/vlan", other),
        ("/d/vlan", Target::Word),
        ("/a/peer", entry),
        ("/c/peer", Target::Missing),
    ] {
        assert_eq!(link(&links, from), &to, "{from}");
    }
}

#[test]
fn each_class_that_the_types_name_is_there() {
    /// The classes that the types use, and the words that a link expects.
    fn walk(value: &Value, used: &mut BTreeSet<String>, words: &mut [BTreeSet<String>; 2]) {
        let texts = |values: &mut dyn Iterator<Item = &Value>| -> Vec<String> {
            values
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        match value {
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) == Some("block") {
                    used.extend(map.get("class").and_then(Value::as_str).map(str::to_owned));
                }
                match map.get("classes") {
                    Some(Value::Object(classes)) if map.contains_key("by") => {
                        used.extend(texts(&mut classes.values()));
                        words[0].extend(classes.keys().cloned());
                    }
                    Some(Value::Array(classes)) => words[1].extend(texts(&mut classes.iter())),
                    _ => {}
                }
                map.values().for_each(|value| walk(value, used, words));
            }
            Value::Array(values) => values.iter().for_each(|value| walk(value, used, words)),
            _ => {}
        }
    }
    for text in [
        include_str!("../../../catalogue/documents/as3.json"),
        include_str!("../../../catalogue/documents/as3-settings.json"),
        include_str!("../../../catalogue/documents/fast.json"),
        include_str!("../../../catalogue/documents/iapps.json"),
        include_str!("../../../catalogue/documents/iapps-lx.json"),
        include_str!("../../../catalogue/documents/declarative-api.json"),
    ] {
        let schema = Schema::parse(text).unwrap();
        let (mut used, mut words) = (BTreeSet::new(), Default::default());
        walk(&serde_json::from_str(text).unwrap(), &mut used, &mut words);
        // A class that no document has is the root of a reply.
        assert!(used.iter().all(|name| schema.classes.contains_key(name)));
        let [selected, linked] = words;
        assert!(
            linked.is_subset(&selected),
            "{:?}",
            linked.difference(&selected)
        );
    }
}

#[test]
fn the_name_of_a_template_selects_its_parameters() {
    let request = |name: &str| {
        json!({"name": name, "parameters": {
            "tenant_name": "shop", "app_name": "web", "virtual_address": "192.0.2.10",
            "virtual_port": 443, "irule_names": ["/Common/one"], "make_pool": "yes"}})
    };
    let schema = fast();
    let own = request("bigip-fast-templates/http");
    assert_eq!(
        shown(&schema.check(&own)),
        ["/parameters/make_pool: expected flag"]
    );
    let rule = Target::Device {
        path: "/Common/one".into(),
        kinds: vec!["ltm/rule".into()],
    };
    let list = json!([own]);
    assert_eq!(
        link(&schema.links(&list), "/0/parameters/irule_names/0"),
        &rule
    );

    // The types do not have the templates of other people.
    let other = request("our-templates/web");
    assert_eq!(schema.check(&other), []);
    assert_eq!(schema.links(&other), []);
}

#[test]
fn a_classic_iapp_has_a_template_and_encrypted_columns() {
    let schema = iapps();
    let parameters = json!({
        "variables": [{"name": "web__port", "value": "443", "encrypted": "no"}],
        "lists": [{"name": "web__rules", "value": ["/Common/one"]}],
        "tables": [{"name": "web__members", "columnNames": ["addr", "key"],
                    "encryptedColumns": ["key"], "rows": [{"row": ["192.0.2.21", 80]}]}],
    });
    assert_eq!(shown(&schema.check(&parameters)), Vec::<String>::new());
    let mut service = parameters;
    service["name"] = json!("web");
    service["template"] = json!("/Common/f5.http");
    service["trafficGroup"] = json!("default");
    assert_eq!(shown(&schema.check(&service)), Vec::<String>::new());
    let links = schema.links(&service);
    assert_eq!(link(&links, "/trafficGroup"), &Target::Word);
    let template = Target::Device {
        path: "/Common/f5.http".into(),
        kinds: vec!["sys/application/template".into()],
    };
    assert_eq!(link(&links, "/template"), &template);
    let column = Target::Document {
        path: "/tables/0/columnNames/1".into(),
        class: None,
        expected: true,
    };
    assert_eq!(link(&links, "/encryptedColumns/0"), &column);
}

#[test]
fn an_input_of_an_iapps_lx_block_has_the_type_that_it_names() {
    let block = |kind: &str, value: Value| {
        let base = "https://localhost/mgmt/shared/iapp/blocks/a9f2603e-ef64-3556-9074-744bf0d79738";
        json!({"name": "web", "state": "UNBOUND", "baseReference": {"link": base},
               "inputProperties": [{"id": "one", "type": kind, "value": value}]})
    };
    let schema = iapps_lx();
    for (kind, value) in [
        ("STRING", json!("x")),
        ("NUMBER", json!(80.0)),
        ("BOOLEAN", json!(true)),
        ("JSON", json!([{"ip": "192.0.2.71", "port": 80}])),
        (
            "REFERENCE",
            json!({"link": "https://localhost/mgmt/tm/ltm/pool"}),
        ),
        (
            "PROPERTIES",
            json!([{"id": "two", "type": "STRING", "value": "x"}]),
        ),
    ] {
        assert_eq!(
            shown(&schema.check(&block(kind, value))),
            Vec::<String>::new(),
            "{kind}"
        );
    }
    let wrong = block("NUMBER", json!("80"));
    assert_eq!(
        shown(&schema.check(&wrong)),
        ["/inputProperties/0/value: expected number"]
    );
    let links = schema.links(&wrong);
    let Target::Device { kinds, .. } = link(&links, "/baseReference/link") else {
        panic!("a template is on the device");
    };
    assert_eq!(kinds, &["sys/iapps-lx-block"]);
}

#[test]
fn a_resource_of_the_declarative_api_has_a_native_kind() {
    let document = json!({"name": "shop", "partition": "Common", "resources": [
        {"kind": "tm:ltm:pool", "properties": {"name": "web", "minActiveMembers": 1}},
        {"kind": "tm:ltm:profile:http", "properties": {"name": "web"}},
    ]});
    let schema = declarative_api();
    assert_eq!(schema.check(&document), []);
    let natives = schema.natives(&document);
    let found: Vec<_> = natives
        .iter()
        .map(|one| (one.path.as_str(), one.kind.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("/resources/0/properties", "ltm/pool"),
            ("/resources/1/properties", "ltm/profile/http"),
        ]
    );
}

#[test]
fn the_open_gaps_are_known() {
    assert_eq!(iapps().untyped(), Vec::<String>::new());
    assert_eq!(iapps_lx().untyped(), ["Property.value"]);
    assert_eq!(declarative_api().untyped(), Vec::<String>::new());
    assert_eq!(
        as3().untyped(),
        [
            "ADC_Common.verifiers.*",
            "ADC_constants.*.*",
            "AS3_Patch_Item.value.*",
            "Certificate_pkcs12Options.internalOnly.*.*",
            "Constants.*",
            "Policy_Action_Persist.disable.*",
            "Tenant.verifiers.*",
        ]
    );
    assert_eq!(
        fast().untyped(),
        [
            "FastApplication.view.*",
            "FastApplicationDefinition.parameters.*",
            "FastApplicationResponse_message.parameters.*",
            "FastAs3App_constants_fast.view.*",
            "Rendered.appDef.*",
            "Task.parameters.*",
            "Template.defaultParameters.*",
            "Template.definitions.*",
            "Template.httpForward.*",
        ]
    );
}

#[test]
fn an_outline_gives_the_class_and_the_variant_of_each_block() {
    let outline = as3().outline(&shop());
    let class = |path: &str| {
        let found = outline.iter().find(|block| block.path == path);
        found.map(|block| block.class.as_str())
    };
    assert_eq!(class(""), Some("ADC"));
    assert_eq!(class("/shop"), Some("Tenant"));
    assert_eq!(class("/shop/web"), Some("Application:https"));
    assert_eq!(class("/shop/web/serviceMain"), Some("Service_HTTPS"));
    assert_eq!(class("/shop/web/check"), Some("Monitor:http"));
    assert_eq!(class("/shop/web/backend/monitors/1"), None);

    let document = json!({"class": "Device", "Common": {
        "class": "Tenant",
        "self": {"class": "SelfIp", "address": "192.0.2.1", "peers": [{"name": "a"}]},
        "other": {"class": "Later"},
    }});
    let outline = names().outline(&document);
    let classes: Vec<_> = outline
        .iter()
        .map(|one| (one.path.as_str(), one.class.as_str()))
        .collect();
    assert_eq!(
        classes,
        [
            ("", "Device"),
            ("/Common", "Tenant"),
            ("/Common/self", "SelfIp"),
            ("/Common/self/peers/0", "SelfIp.peers"),
        ]
    );
}

/// Each text of the document with a secret in its place, but not the class.
fn with_secrets(value: &mut Value) {
    match value {
        Value::Object(map) => {
            let fields = map.iter_mut().filter(|(name, _)| *name != "class");
            fields.for_each(|(_, value)| with_secrets(value));
        }
        Value::Array(all) => all.iter_mut().for_each(with_secrets),
        Value::String(text) => *text = "hunter2".into(),
        _ => {}
    }
}

#[test]
fn an_outline_and_a_finding_never_have_a_value_of_the_document() {
    let onboarding = json!({
        "schemaVersion": "1.47.0",
        "class": "Device",
        "Common": {
            "class": "Tenant",
            "license": {"class": "License", "licenseType": "regKey", "regKey": "A"},
            "admin": {"class": "User", "userType": "regular", "password": "A"},
            "new": {"class": "NewClass", "password": "A", "block": {"secret": "A"}},
        },
    });
    let own = read(include_str!("../../../catalogue/documents/do.json"));
    for (schema, mut document) in [(as3(), shop()), (own, onboarding)] {
        let before = schema.outline(&document).len();
        with_secrets(&mut document);
        assert!(document.to_string().contains("hunter2"));
        let outline = schema.outline(&document);
        let found = schema.check(&document);
        assert!(before > 0 && !outline.is_empty() && !found.is_empty());
        let shown = format!(
            "{outline:?} {} {found:?} {} {:?}",
            json!(outline),
            json!(found),
            shown(&found)
        );
        assert!(!shown.contains("hunter2"), "{shown}");
    }
}

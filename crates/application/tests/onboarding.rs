// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A Declarative Onboarding declaration, from typed objects and from JSON.

use bigip_application::document::Target;
use bigip_application::onboarding::{
    Address, DbVariables, Declaration, License, LicenseRegKey, LicenseType, Object, Route,
    RouteNetwork, Secret, SelfIp, SelfIpAllowService, SnmpCommunity, SnmpTrapDestination, User,
    UserType, Vlan, VlanCmpHash, VlanInterface,
};
use serde_json::{Value, json};

fn declaration(common: &Value) -> Value {
    let mut document =
        json!({"class": "Device", "schemaVersion": "1.47.0", "async": true, "Common": common});
    document["Common"]["class"] = "Tenant".into();
    document
}

fn read(common: &Value) -> Declaration {
    Declaration::from_json(declaration(common)).unwrap()
}

#[test]
fn typed_objects_give_the_document_of_the_engine() {
    let mut vlan = Vlan::new(vec![VlanInterface::new("1.1")]);
    vlan.tag = Some(10);
    vlan.cmp_hash = Some(VlanCmpHash::DstIp);
    let mut address = SelfIp::new("192.0.2.5%1/24".parse().unwrap(), "internal");
    address.allow_service = Some(SelfIpAllowService::List(vec!["tcp:443".into()]));
    let mut route = Route::default();
    route.gw = Some("192.0.2.1".parse().unwrap());
    route.network = Some(RouteNetwork::DefaultInet6);
    let mut key = LicenseRegKey::default();
    key.reg_key = Some(Secret::from("fixture-key"));

    let mut built = Declaration::new("1.47.0");
    built.set_hostname("edge.example.org");
    built.insert("internal", vlan);
    built.insert("internal-self", address);
    built.insert("gateway", route);
    built.insert("license", License::new(LicenseType::RegKey(key)));
    let mut settings = built.settings().unwrap();
    settings.r#async = Some(true);
    built.set_settings(&settings);

    let expected = declaration(&json!({
        "hostname": "edge.example.org",
        "internal": {"class": "VLAN", "tag": 10, "cmpHash": "dst-ip", "interfaces": [{"name": "1.1"}]},
        "internal-self": {"class": "SelfIp", "address": "192.0.2.5%1/24", "vlan": "internal",
                          "allowService": ["tcp:443"]},
        "gateway": {"class": "Route", "gw": "192.0.2.1", "network": "default-inet6"},
        "license": {"class": "License", "licenseType": "regKey", "regKey": "fixture-key"},
    }));
    assert_eq!(built.as_json(), &expected);
    assert_eq!(built.warnings(), []);
    assert_eq!(Declaration::from_json(expected).unwrap(), built);
}

#[test]
fn a_link_gives_the_object_that_it_names() {
    let read = read(&json!({
        "internal": {"class": "VLAN", "tag": 10, "interfaces": [{"name": "1.1"}]},
        "one": {"class": "SelfIp", "address": "192.0.2.5/24", "vlan": "internal"},
        "two": {"class": "SelfIp", "address": "192.0.2.6/24", "vlan": "/Common/external"},
    }));
    let link = read.link("one", "vlan").unwrap();
    let (name, vlan) = read.follow::<Vlan>(&link).unwrap().unwrap();
    assert_eq!((name.as_str(), vlan.tag), ("internal", Some(10)));
    assert_eq!(read.follow::<SelfIp>(&link).unwrap(), None);
    let link = read.link("two", "vlan").unwrap();
    assert!(matches!(&link.target, Target::Device { path, .. } if path == "/Common/external"));
    assert_eq!(read.follow::<Vlan>(&link).unwrap(), None);
    let names: Vec<_> = read
        .of::<SelfIp>()
        .unwrap()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["one", "two"]);
}

#[test]
fn a_read_follows_a_pointer_and_takes_a_number_as_text() {
    let read = read(&json!({
        "one": {"class": "SelfIp", "address": "192.0.2.5/24", "vlan": "internal"},
        "gateway": {"class": "Route", "gw": "/Common/one/address", "mtu": "1500", "localOnly": "true"},
        "circle": {"class": "Route", "gw": "/Common/circle/gw"},
        "db": {"class": "DbVariables", "ui.advisory.enabled": true, "/Common/one": 5},
    }));
    let route = read.get::<Route>("gateway").unwrap().unwrap();
    let address: Address = "192.0.2.5/24".parse().unwrap();
    assert_eq!(
        (route.gw, route.mtu, route.local_only),
        (Some(address), Some(1500), Some(true))
    );
    read.get::<Route>("circle").unwrap_err();
    let db = read.get::<DbVariables>("db").unwrap().unwrap();
    assert_eq!(db.entries["ui.advisory.enabled"], true);
    // The document itself does not change.
    assert_eq!(read.as_json()["Common"]["gateway"]["mtu"], "1500");
}

#[test]
fn a_wrong_type_is_an_error_and_an_unknown_name_is_a_warning() {
    let wrong = declaration(&json!({
        "user": {"class": "User", "userType": "regular", "password": ["fixture-word"]},
        "internal": {"class": "VLAN", "tag": "fixture-word", "interfaces": []},
    }));
    let error = Declaration::from_json(wrong).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the DO declaration does not follow its types: /Common/internal/tag: expected integer; \
         /Common/user/password: expected text"
    );
    let read = read(&json!({
        "internal": {"class": "VLAN", "newer": 1, "cmpHash": "new-word", "interfaces": []},
        "later": {"class": "NewerClass", "a": 1},
    }));
    assert_eq!(read.warnings().len(), 3);
    let vlan = read.get::<Vlan>("internal").unwrap().unwrap();
    assert_eq!(
        vlan.cmp_hash,
        Some(VlanCmpHash::OtherWord("new-word".into()))
    );
    read.object("later").unwrap_err();
    assert_eq!(read.as_json()["Common"]["internal"]["newer"], 1);
}

#[test]
fn a_text_of_the_error_or_the_debug_form_has_no_secret() {
    const WORD: &str = "fixture-word";
    let read = read(&json!({
        "admin": {"class": "User", "userType": "regular", "password": WORD},
        "trap": {"class": "SnmpTrapDestination", "version": "9", "destination": "a", "port": 1, "community": WORD},
        WORD: {"class": "SnmpCommunity", "newer": 1},
    }));
    let user = read.get::<User>("admin").unwrap().unwrap();
    let UserType::Regular(regular) = &user.user_type else {
        panic!("expected a regular user");
    };
    assert_eq!(regular.password.as_ref().unwrap().expose(), WORD);
    let trap = read.get::<SnmpTrapDestination>("trap").unwrap_err();
    let mut hidden = declaration(&json!({}));
    hidden["Common"][WORD] = json!({"class": "SnmpCommunity", "oid": {}});
    let refused = Declaration::from_json(hidden).unwrap_err();
    for text in [
        format!("{user:?} {read:?} {trap:?} {trap} {refused:?} {refused}"),
        format!("{:?}", read.warnings()),
        format!("{:?}", read.get::<SnmpCommunity>(WORD).unwrap()),
    ] {
        assert!(!text.contains(WORD), "{text}");
    }
}

/// A trap of SNMP version 3 defines its own user, so the name is not a link.
#[test]
fn the_security_name_of_a_trap_is_a_text() {
    let read = read(&json!({"trap": {
        "class": "SnmpTrapDestination", "version": "3", "destination": "192.0.2.10",
        "port": 8080, "network": "management",
        "securityName": "someSnmpUser",
        "authentication": {"protocol": "sha", "password": "fixture-word"},
    }}));
    let trap = read.get::<SnmpTrapDestination>("trap").unwrap().unwrap();
    assert!(format!("{trap:?}").contains("someSnmpUser"));
    assert_eq!(read.link("trap", "securityName"), None);
    assert_eq!(read.warnings(), []);
}

#[test]
fn an_object_goes_away_and_a_property_of_the_tenant_stays() {
    let mut read = read(&json!({"hostname": "a.example.org", "one": {"class": "DbVariables"}}));
    assert!(!read.remove("hostname") && !read.remove("two") && read.remove("one"));
    assert_eq!(
        read.tenant().unwrap().hostname.as_deref(),
        Some("a.example.org")
    );
    assert_eq!(read.object("one").unwrap(), None::<Object>);
}

#[test]
fn a_declaration_can_be_in_its_envelope() {
    let inside =
        declaration(&json!({"one": {"class": "SelfIp", "address": "192.0.2.5/24", "vlan": "two"}}));
    let envelope = json!({"class": "DO", "targetHost": "192.0.2.9", "targetPassphrase": "fixture-word",
                          "declaration": inside});
    let read = Declaration::from_json(envelope).unwrap();
    let target = read.envelope().unwrap().unwrap();
    assert_eq!(target.target_host.as_deref(), Some("192.0.2.9"));
    assert!(!format!("{target:?}").contains("fixture-word"));
    assert!(read.get::<SelfIp>("one").unwrap().is_some());
    assert!(read.link("one", "vlan").is_some());
    for wrong in [
        json!("/one"),
        json!({}),
        json!([]),
        json!({"class": "ADC"}),
        json!({"class": "DO", "declaration": "/a"}),
    ] {
        Declaration::from_json(wrong).unwrap_err();
    }
}

#[test]
fn an_address_keeps_its_route_domain_and_its_prefix() {
    for text in [
        "192.0.2.5",
        "192.0.2.5%1",
        "192.0.2.5/24",
        "2001:db8::5%65534/64",
    ] {
        assert_eq!(text.parse::<Address>().unwrap().to_string(), text);
    }
    let mask: Address = "192.0.2.0/255.255.255.0".parse().unwrap();
    assert_eq!(mask.prefix, Some(24));
    for wrong in [
        "",
        "192.0.2.5/33",
        "192.0.2.5/255.0.255.0",
        "192.0.2.5%a",
        "a",
        "192.0.2.5/ffff::",
    ] {
        wrong.parse::<Address>().unwrap_err();
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Rust types of AS3 and FAST documents.
#![cfg(feature = "document-types")]

use bigip_application::as3::{
    Address, Certificate, DataGroup, DataGroupStorageType, Declaration, HttpProfile,
    HttpProfileProxyType, Monitor, MonitorType, Place, Pool, PoolMember, PoolMonitor, Reference,
    ServiceHttps, Tenant, TlsServer,
};
use bigip_application::document::{Level, Target};
use bigip_application::fast::{
    Document, FastApplicationDefinition, FastApplicationDefinitionName, HttpParameters, Settings,
};
use serde_json::{Value, json};

fn declaration(application: &Value) -> Value {
    let mut application = application.clone();
    application["class"] = "Application".into();
    json!({"class": "ADC", "schemaVersion": "3.56.0",
           "shop": {"class": "Tenant", "web": application}})
}

fn read(application: &Value) -> Declaration {
    Declaration::from_json(declaration(application)).unwrap()
}

fn web(name: &str) -> Place {
    Place::new("shop", "web", name)
}

/// The document of `typed_objects_give_the_document_of_as3`.
fn shop() -> Value {
    json!({
        "serviceMain": {"class": "Service_HTTPS", "pool": "web-pool", "serverTLS": {"use": "tls"},
                        "virtualAddresses": ["198.51.100.10", {"bigip": "/Common/shared-address"}]},
        "tls": {"class": "TLS_Server", "certificates": [{"certificate": "web-cert"}]},
        "web-cert": {"class": "Certificate", "certificate": {"bigip": "/Common/default.crt"},
                     "privateKey": "fixture-key"},
        "web-pool": {"class": "Pool", "monitors": ["http", {"use": "own"}],
                     "members": [{"servicePort": 80, "serverAddresses": ["192.0.2.10%2"]}]},
        "own": {"class": "Monitor", "monitorType": "http", "send": "GET /"},
    })
}

#[test]
fn typed_objects_give_the_document_of_as3() {
    let read = read(&shop());
    let mut built = Declaration::new("3.56.0");
    built.insert(
        &web("serviceMain"),
        read.get::<ServiceHttps>(&web("serviceMain"))
            .unwrap()
            .unwrap(),
    );
    built.insert(
        &web("tls"),
        read.get::<TlsServer>(&web("tls")).unwrap().unwrap(),
    );
    built.insert(
        &web("web-cert"),
        read.get::<Certificate>(&web("web-cert")).unwrap().unwrap(),
    );

    let mut member = PoolMember::new(80);
    let address: Address = "192.0.2.10%2".parse().unwrap();
    member.server_addresses = Some(vec![address]);
    let mut pool = Pool::default();
    pool.members = Some(vec![member]);
    pool.monitors = Some(vec![PoolMonitor::Http, Reference::Use("own".into()).into()]);
    built.insert(&web("web-pool"), pool);
    let own = read.get::<Monitor>(&web("own")).unwrap().unwrap();
    let MonitorType::Http(http) = &own.monitor_type else {
        panic!("the monitor is of type http");
    };
    assert_eq!(http.send.as_deref(), Some("GET /"));
    built.insert(&web("own"), own);

    assert_eq!(built.as_json(), &declaration(&shop()));
    assert_eq!(built.warnings(), []);
    assert!(built.remove(&web("own")) && !built.remove(&web("own")));
}

#[test]
fn a_link_gives_the_object_that_it_names() {
    let read = read(&shop());
    let service = web("serviceMain");
    for property in ["pool", "serverTLS"] {
        assert!(read.link(&service, property).is_some(), "{property}");
    }
    let link = read.link(&service, "pool").unwrap();
    let (place, pool) = read.follow::<Pool>(&link).unwrap().unwrap();
    assert_eq!(place, web("web-pool"));
    assert_eq!(pool.members.unwrap()[0].service_port, 80);
    assert_eq!(read.follow::<Monitor>(&link).unwrap(), None);
    let link = read.link(&service, "virtualAddresses/1").unwrap();
    assert!(
        matches!(&link.target, Target::Device { path, .. } if path == "/Common/shared-address")
    );
    assert_eq!(read.of::<Pool>().unwrap().len(), 1);
    assert_eq!(read.objects().len(), 5);
}

#[test]
fn a_read_adds_the_defaults_that_select_a_type() {
    let read = read(&json!({
        "profile": {"class": "HTTP_Profile", "trustXFF": true},
        "group": {"class": "Data_Group", "keyDataType": "string", "records": [{"key": "a"}]},
        "constants": {"class": "Constants", "note": 1},
    }));
    let profile = read.get::<HttpProfile>(&web("profile")).unwrap().unwrap();
    assert_eq!(profile.proxy_type, HttpProfileProxyType::Reverse);
    let group = read.get::<DataGroup>(&web("group")).unwrap().unwrap();
    assert!(matches!(
        group.storage_type,
        DataGroupStorageType::Internal(_)
    ));
    // The constants are a property of the application, not an object of it.
    assert_eq!(read.objects().len(), 2);
    let application = read.application("shop", "web").unwrap().unwrap();
    assert_eq!(application.constants.unwrap().entries["note"], 1);
}

#[test]
fn settings_change_without_the_objects() {
    let mut read = read(&shop());
    let mut tenant = Tenant::default();
    tenant.default_route_domain = Some(5);
    read.set_tenant("shop", &tenant);
    let mut settings = read.settings().unwrap();
    settings.id = Some("one".into());
    read.set_settings(&settings);
    let document = read.as_json();
    assert_eq!(document["class"], "ADC");
    assert_eq!(document["id"], "one");
    assert_eq!(document["shop"]["class"], "Tenant");
    assert_eq!(document["shop"]["defaultRouteDomain"], 5);
    assert_eq!(read.objects().len(), 5);
}

#[test]
fn no_text_shows_a_secret() {
    let read = read(&shop());
    let certificate = read.get::<Certificate>(&web("web-cert")).unwrap().unwrap();
    assert!(!format!("{read:?} {certificate:?}").contains("fixture-key"));
    let mut wrong = declaration(&shop());
    wrong["shop"]["web"]["web-cert"]["privateKey"] = json!(["fixture-key"]);
    let error = Declaration::from_json(wrong).unwrap_err().to_string();
    assert!(error.contains("/shop/web/web-cert/privateKey"), "{error}");
    assert!(!error.contains("fixture-key"));
}

#[test]
fn a_request_around_the_declaration_stays() {
    let request = json!({"class": "AS3", "action": "deploy", "declaration": declaration(&shop())});
    let read = Declaration::from_json(request.clone()).unwrap();
    assert_eq!(read.objects().len(), 5);
    assert!(read.request().unwrap().is_some());
    assert_eq!(read.into_json(), request);
    let other = Declaration::from_json(json!({"class": "Device"})).unwrap_err();
    assert!(
        other
            .to_string()
            .starts_with("the AS3 declaration does not follow its types")
    );
}

#[test]
fn a_fast_request_has_the_parameters_of_its_template() {
    let request = json!({
        "name": "bigip-fast-templates/http",
        "parameters": {"tenant_name": "shop", "app_name": "web", "virtual_address": "198.51.100.10",
                       "virtual_port": 443},
    });
    let read = FastApplicationDefinition::from_json(&request).unwrap();
    let FastApplicationDefinitionName::BigipFastTemplatesHttp(http) = &read.name else {
        panic!("the request is for the template http");
    };
    let http: &HttpParameters = http;
    assert_eq!(http.virtual_port, Some(443));
    assert_eq!(read.to_json(), request);

    let own = json!({"name": "own/template", "parameters": {"word": "fixture-secret"}});
    let read = FastApplicationDefinition::from_json(&own).unwrap();
    assert!(!format!("{read:?}").contains("fixture-secret"));
    assert_eq!(read.to_json(), own);

    let wrong =
        json!({"name": "bigip-fast-templates/http", "parameters": {"virtual_port": ["fixture"]}});
    let findings = FastApplicationDefinition::findings(&wrong);
    assert!(findings.iter().any(|one| one.level() == Level::Error));
    let error = FastApplicationDefinition::from_json(&wrong).unwrap_err();
    assert!(!error.to_string().contains("fixture"));
}

#[test]
fn a_provider_without_its_type_is_the_first_that_fits() {
    let settings = json!({"ipamProviders": [
        {"serviceType": "Generic", "name": "one", "password": "fixture-word"},
    ]});
    let read = Settings::from_json(&settings).unwrap();
    assert!(!format!("{read:?}").contains("fixture-word"));
    assert_eq!(read.to_json(), settings);
}

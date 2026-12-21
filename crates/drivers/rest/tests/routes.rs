// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use bigip_call::{Call, Problem};
use bigip_driver_rest::{
    RestDriver,
    routes::{Endpoint, EndpointPath, InspectMethod, PathError, RouteCatalogue},
};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};

const METHODS: [(&str, InspectMethod); 3] = [
    ("GET", InspectMethod::Get),
    ("HEAD", InspectMethod::Head),
    ("OPTIONS", InspectMethod::Options),
];

fn has_method(endpoint: &Endpoint, method: &str) -> bool {
    let includes = |methods: &[String]| methods.iter().any(|entry| entry == method);
    endpoint.captures.values().any(|capture| {
        includes(&capture.allow)
            || includes(&capture.exercised)
            || (method == "OPTIONS" && capture.options_status.is_some())
    }) || endpoint.templates.iter().any(|template| {
        includes(&template.documented)
            || includes(&template.advertised)
            || includes(&template.exercised)
    }) || endpoint
        .vendor
        .iter()
        .any(|source| includes(&source.methods))
}

struct Fixture<'a> {
    method: &'a str,
    target: &'a str,
    sent: AtomicBool,
}

impl HttpExchange for &Fixture<'_> {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert!(
            !self.sent.swap(true, Ordering::Relaxed),
            "inspection replayed a request"
        );
        assert_eq!(request.method, self.method);
        assert_eq!(request.path, self.target);
        assert_eq!(request.header_value("Accept"), Some("*/*"));
        assert_eq!(request.body, b"");
        Ok(HttpReply {
            status: 403,
            headers: vec![
                ("x-fixture".into(), "first".into()),
                ("x-fixture".into(), "second".into()),
            ],
            body: if self.method == "HEAD" {
                vec![]
            } else {
                vec![0, 255]
            },
        })
    }
}

fn bind(endpoint: &Endpoint) -> (EndpointPath, String) {
    let mut keys = Vec::new();
    let mut target = String::new();
    for component in endpoint.path().trim_start_matches('/').split('/') {
        target.push('/');
        if component.starts_with(['{', '<']) {
            let index = keys.len();
            keys.push(format!("/Tenant/App/item-{index}"));
            write!(target, "~Tenant~App~item-{index}").unwrap();
        } else {
            target.push_str(component);
        }
    }
    let names = keys.iter().map(String::as_str).collect::<Vec<_>>();
    let bound = endpoint
        .bind(&names)
        .unwrap()
        .with_query(&[("$select", "fullPath,generation"), ("name", "a & b")]);
    target.push_str("?%24select=fullPath%2Cgeneration&name=a%20%26%20b");
    (bound, target)
}

#[test]
fn catalogue_read_requests_reach_the_scripted_transport() {
    let mut checked = Vec::new();
    for endpoint in RouteCatalogue::v21().endpoints() {
        let (bound, target) = bind(endpoint);
        for (verb, method) in METHODS {
            if !has_method(endpoint, verb) {
                continue;
            }
            let fixture = Fixture {
                method: verb,
                target: &target,
                sent: AtomicBool::new(false),
            };
            let response = RestDriver::new(&fixture)
                .inspect_endpoint(&Call::new(), &bound, method)
                .unwrap_or_else(|error| panic!("{verb} {}: {error}", endpoint.path()));
            assert!(fixture.sent.load(Ordering::Relaxed));
            assert_eq!(response.status, 403);
            assert_eq!(
                response
                    .headers
                    .iter()
                    .filter(|(name, _)| name == "x-fixture")
                    .map(|(_, value)| value.as_str())
                    .collect::<Vec<_>>(),
                ["first", "second"]
            );
            let expected: &[u8] = if verb == "HEAD" { &[] } else { &[0, 255] };
            assert_eq!(response.body, expected);
            checked.push(format!("rest:{verb} {}", endpoint.path()));
        }
    }
    checked.sort_unstable();
    assert_ne!(checked, [] as [String; 0]);
    if let Some(path) = std::env::var_os("BIGIP_REST_REQUEST_REPORT") {
        std::fs::write(path, serde_json::to_vec_pretty(&checked).unwrap()).unwrap();
    }
}

#[test]
fn a_cancelled_inspection_does_not_reach_the_transport() {
    let endpoint = RouteCatalogue::v21()
        .endpoint("/mgmt/tm/sys/version")
        .unwrap()
        .bind(&[])
        .unwrap();
    let call = Call::new();
    call.cancel();
    let fixture = Fixture {
        method: "GET",
        target: endpoint.as_str(),
        sent: AtomicBool::new(false),
    };
    let error = RestDriver::new(&fixture)
        .inspect_endpoint(&call, &endpoint, InspectMethod::Get)
        .unwrap_err();
    assert_eq!(error.code, "bigip.call.cancelled");
    assert!(!fixture.sent.load(Ordering::Relaxed));
}

#[test]
fn the_catalog_covers_v21_and_keeps_each_profile_separate() {
    let catalog = RouteCatalogue::v21();
    assert_eq!(catalog.profiles.len(), 4);
    assert_eq!(
        catalog
            .endpoints()
            .iter()
            .filter(|row| row.has_v21_evidence())
            .count(),
        4847
    );
    assert_eq!(catalog.profiles_for("21.1.0.1", "0.0.26").count(), 4);
    assert_eq!(catalog.profiles_for("21.1.0.1", "other").count(), 0);
    for endpoint in catalog.endpoints() {
        let parameters = endpoint
            .path()
            .split('/')
            .filter(|part| part.starts_with(['{', '<']))
            .map(|_| "fixture")
            .collect::<Vec<_>>();
        let bound = endpoint
            .bind(&parameters)
            .unwrap_or_else(|error| panic!("{}: {error}", endpoint.path()));
        assert!(!bound.as_str().contains(['{', '<']));
    }
    let gtm = catalog.endpoint("/mgmt/tm/gtm/wideip").unwrap();
    assert_eq!(gtm.captures["ha"].options_status, Some(404));
    assert_eq!(gtm.captures["gtm-sync-only"].options_status, Some(200));
}

#[test]
fn a_named_read_requires_the_reply_to_identify_the_requested_object() {
    use bigip_call::Class;
    use serde_json::json;

    const NAME: &str = "/Common/web";
    const KIND: &str = "tm:ltm:pool:poolstate";

    struct Named(u16, serde_json::Value);

    impl HttpExchange for Named {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            assert_eq!(request.method, "GET");
            assert_eq!(
                request.path,
                "/mgmt/tm/ltm/pool/~Common~web?expandSubcollections=true"
            );
            Ok(HttpReply {
                status: self.0,
                headers: Vec::new(),
                body: self.1.to_string().into_bytes(),
            })
        }
    }

    let call = Call::new();
    let endpoint = RouteCatalogue::v21()
        .endpoint("/mgmt/tm/ltm/pool/{resource-id}")
        .unwrap()
        .bind(&[NAME])
        .unwrap()
        .with_query(&[("expandSubcollections", "true")]);
    let read =
        |status, body| RestDriver::new(Named(status, body)).get_named(&call, &endpoint, KIND, NAME);
    let pool = json!({"kind": KIND, "fullPath": NAME, "generation": 2});
    assert_eq!(read(200, pool.clone()).unwrap(), Some(pool));
    for incorrect in [
        json!({"kind": KIND, "fullPath": "/Common/other"}),
        json!({"kind": "tm:ltm:node:nodestate", "fullPath": NAME}),
    ] {
        assert_eq!(read(200, incorrect).unwrap_err().class, Class::Integrity);
    }

    let absent = "01020036:3: The requested Pool (/Common/web) was not found.";
    assert_eq!(
        read(404, json!({"code": 404, "apiError": 3, "message": absent})).unwrap(),
        None
    );
    assert_eq!(
        read(
            400,
            json!({"code": 400, "kind": ":resterrorresponse", "message": absent})
        )
        .unwrap(),
        None
    );
    for unclear in [
        json!({"code": 404, "message": "unknown route", "kind": ":resterrorresponse"}),
        json!({"code": 404, "message": "Object not found - /Common/other", "apiError": 1}),
        json!({"code": 404, "message": absent}),
    ] {
        let problem = read(404, unclear).unwrap_err();
        assert_eq!(problem.class, Class::Unknown);
        assert_eq!(problem.native.status, Some(404));
    }
}

#[test]
fn bind_keys_and_queries_without_changing_the_request_target() {
    let catalog = RouteCatalogue::v21();
    let route = catalog
        .endpoint("/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}")
        .unwrap();
    let path = route
        .bind(&["/Common/app/pool", "/Common/2001:db8::1%7.443"])
        .unwrap();
    assert_eq!(
        path.with_query(&[("$select", "fullPath,generation"), ("name", "a&b")])
            .as_str(),
        "/mgmt/tm/ltm/pool/~Common~app~pool/members/~Common~2001%3Adb8%3A%3A1%257.443?%24select=fullPath%2Cgeneration&name=a%26b"
    );
    assert_eq!(
        route.bind(&["/Common/pool"]),
        Err(PathError::ParameterCount)
    );
    assert_eq!(
        route.bind(&["/Common/../pool", "x"]),
        Err(PathError::InvalidParameter)
    );
    assert_eq!(
        route.bind(&["//elsewhere/pool", "x"]),
        Err(PathError::InvalidParameter)
    );
}

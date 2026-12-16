// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{cell::Cell, fmt::Write as _};

use bigip_device::{
    api::{Api, Change},
    http::{HeaderMap, Request, Response},
    routes::{Endpoint, InspectMethod, RouteCatalogue},
    transport::{self, Transport},
};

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
    sent: Cell<bool>,
}

impl Transport for &Fixture<'_> {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error> {
        assert!(!self.sent.replace(true), "inspection replayed a request");
        assert_eq!(request.method().as_str(), self.method);
        assert_eq!(
            request.uri().path_and_query().unwrap().as_str(),
            self.target
        );
        assert!(request.uri().scheme().is_none() && request.uri().authority().is_none());
        assert_eq!(request.headers()["accept"], "*/*");
        assert_eq!(request.body().as_slice(), b"");
        Ok(Response::builder()
            .status(403)
            .header("x-fixture", "first")
            .header("x-fixture", "second")
            .body(if self.method == "HEAD" {
                vec![]
            } else {
                vec![0, 255]
            })
            .unwrap())
    }
}

fn bind(endpoint: &Endpoint) -> (bigip_device::routes::EndpointPath, String) {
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

struct ChangeFixture<'a> {
    method: &'a str,
    target: &'a str,
    body: &'a [u8],
    sent: Cell<bool>,
}

impl Transport for &ChangeFixture<'_> {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error> {
        assert!(!self.sent.replace(true), "a change was sent again");
        assert_eq!(request.method().as_str(), self.method);
        assert_eq!(request.uri(), self.target);
        assert_eq!(request.body().as_slice(), self.body);
        assert_eq!(
            request.headers().get("content-type").is_some(),
            !self.body.is_empty()
        );
        Ok(Response::new(request.into_body()))
    }
}

#[test]
fn each_route_accepts_each_kind_of_change() {
    let payload = serde_json::json!({"description": "a \u{e9}"});
    let body = serde_json::to_vec(&payload).unwrap();
    for endpoint in RouteCatalogue::v21().endpoints() {
        let (bound, target) = bind(endpoint);
        for (method, change) in [
            ("POST", Change::Create(&payload)),
            ("PATCH", Change::Modify(&payload)),
            ("PUT", Change::Replace(&payload)),
            ("DELETE", Change::Delete),
        ] {
            let deletes = matches!(change, Change::Delete);
            let fixture = ChangeFixture {
                method,
                target: &target,
                body: if deletes { &[] } else { &body },
                sent: Cell::new(false),
            };
            let answer = Api::new(&fixture)
                .change(&bound, change, HeaderMap::new())
                .unwrap_or_else(|error| panic!("{method} {}: {error}", endpoint.path()));
            assert!(fixture.sent.get());
            assert_eq!(answer.body().is_null(), deletes);
            assert!(deletes || *answer.body() == payload);
        }
    }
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
                sent: Cell::new(false),
            };
            let response = Api::new(&fixture)
                .inspect_endpoint(&bound, method)
                .unwrap_or_else(|error| panic!("{verb} {}: {error}", endpoint.path()));
            assert!(fixture.sent.get());
            assert_eq!(response.status(), 403);
            assert_eq!(
                response
                    .headers()
                    .get_all("x-fixture")
                    .iter()
                    .collect::<Vec<_>>(),
                ["first", "second"]
            );
            let expected: &[u8] = if verb == "HEAD" { &[] } else { &[0, 255] };
            assert_eq!(response.body(), expected);
            checked.push(format!("rest:{verb} {}", endpoint.path()));
        }
    }
    checked.sort_unstable();
    assert_ne!(checked, [] as [String; 0]);
    if let Some(path) = std::env::var_os("BIGIP_REST_REQUEST_REPORT") {
        std::fs::write(path, serde_json::to_vec_pretty(&checked).unwrap()).unwrap();
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::endpoints::kubernetes::{Client, EndpointSlices, Observation, Request};

use super::{Coverage, Health, Lifecycle, Profile, Query, ReadError, SourceError, Time, VecDeque};
use super::{Visibility, json, query, read_with};

struct Api(VecDeque<(&'static str, Result<Observation, SourceError>)>);

impl Client for Api {
    fn page(&mut self, request: &Request<'_>) -> Result<Observation, SourceError> {
        let (token, page) = self.0.pop_front().unwrap();
        assert_eq!(request.next.unwrap_or_default(), token);
        assert_eq!(request.cluster, "fixture-cluster");
        assert_eq!(request.namespace, "fixture-namespace");
        assert_eq!(request.service_uid, "fixture-service-uid");
        assert_eq!(request.service, "shop");
        page
    }
}

fn selection() -> Query {
    let mut selected = query(
        Profile::EndpointSlice,
        &["cluster", "namespace", "service-uid"],
        "east",
    );
    selected.selector = json!({
        "service": "shop",
        "port_name": "web",
        "managers": ["endpointslice-controller.k8s.io"],
        "space": "east",
    });
    selected
}

fn page(revision: &str, continuation: &str, host: u8, terminating: bool) -> Observation {
    let namespace = "fixture-namespace";
    let uid = "fixture-service-uid";
    Observation {
        service: json!({
            "apiVersion": "v1",
            "kind": "Service",
            "metadata": {"namespace": namespace, "name": "shop", "uid": uid, "resourceVersion": "45"},
            "spec": {"publishNotReadyAddresses": true},
        }),
        slices: json!({
            "apiVersion": "discovery.k8s.io/v1",
            "kind": "EndpointSliceList",
            "metadata": {"resourceVersion": revision, "continue": continuation},
            "items": [{
                "addressType": "IPv4",
                "metadata": {
                    "name": format!("shop-{host}"), "namespace": namespace,
                    "uid": format!("slice-{host}"), "resourceVersion": "54",
                    "labels": {
                        "kubernetes.io/service-name": "shop",
                        "endpointslice.kubernetes.io/managed-by": "endpointslice-controller.k8s.io",
                    },
                    "ownerReferences": [{"apiVersion": "v1", "kind": "Service", "name": "shop", "uid": uid}],
                },
                "ports": [{ "name": "web", "protocol": "TCP", "port": 8080 }],
                "endpoints": [{
                    "addresses": [format!("10.42.1.{host}")],
                    "conditions": { "ready": true, "terminating": terminating, "serving": terminating },
                    "targetRef": { "uid": format!("pod-{host}") },
                    "zone": "east-a",
                }],
            }],
        }),
        visibility: Visibility::Complete,
        valid_until: Time(20),
    }
}

fn reader(
    pages: impl IntoIterator<Item = (&'static str, Result<Observation, SourceError>)>,
) -> EndpointSlices<Api> {
    EndpointSlices::new("fixture-cluster".into(), Api(pages.into_iter().collect()))
}

#[test]
fn endpoint_slices_take_port_and_identity_from_the_pinned_service() {
    let query = selection();
    let result = read_with(
        &query,
        &mut reader([
            ("", Ok(page("67", "continued", 3, true))),
            ("continued", Ok(page("67", "", 7, false))),
        ]),
        2,
    )
    .unwrap();
    assert_eq!(result.coverage, Coverage::Complete);
    let (old_socket, old) = result.members.first_key_value().unwrap();
    assert_eq!(old_socket.port, 8080);
    assert_eq!(old.identities.first().unwrap().id, "pod-3");
    assert_eq!(old.lifecycle, Lifecycle::Terminating);
    assert_eq!(old.health, Health::Ready);
    let (_, new) = result.members.last_key_value().unwrap();
    assert_eq!(new.health, Health::Unhealthy);
    assert!(!result.ready(&query, Time(12)));
}

#[test]
fn endpoint_slices_reject_a_recreated_service_and_never_continue_an_expired_snapshot() {
    let query = selection();
    let mut old_owner = page("67", "", 3, false);
    old_owner.slices["items"][0]["metadata"]["ownerReferences"][0]["uid"] = json!("old-service");
    assert!(matches!(
        read_with(&query, &mut reader([("", Ok(old_owner))]), 1),
        Err(ReadError::Source(SourceError::Denied))
    ));
    let mut recreated = page("67", "", 3, false);
    recreated.service["metadata"]["uid"] = json!("new-service");
    assert!(matches!(
        read_with(&query, &mut reader([("", Ok(recreated))]), 1),
        Err(ReadError::Source(SourceError::Denied))
    ));
    assert!(matches!(
        read_with(
            &query,
            &mut reader([
                ("", Ok(page("67", "continued", 3, false))),
                ("continued", Ok(page("68", "", 7, false))),
            ]),
            2
        ),
        Err(ReadError::Generation)
    ));
    assert!(matches!(
        read_with(
            &query,
            &mut reader([
                ("", Ok(page("67", "continued", 3, false))),
                ("continued", Err(SourceError::Unavailable)),
            ]),
            3
        ),
        Err(ReadError::Source(SourceError::Unavailable))
    ));
}

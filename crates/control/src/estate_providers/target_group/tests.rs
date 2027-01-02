// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::VecDeque, fmt::Write, sync::Mutex};

use bigip_orchestrator::estate::{
    contracts::{Binding, Disposition, OperationKey, ReadRequest, Registry},
    endpoints::{EndpointSet, Limits, ReadError, Space, read, register},
    inventory::Coverage,
};
use serde_json::json;

use super::*;
use crate::{
    Problem,
    transport::{HttpReply, HttpRequest},
};

const ARN: &str =
    "arn:aws:elasticloadbalancing:us-west-2:123456789012:targetgroup/shop/fedcba9876543210";
const ENCODED_ARN: &str = "arn%3Aaws%3Aelasticloadbalancing%3Aus-west-2%3A123456789012%3Atargetgroup%2Fshop%2Ffedcba9876543210";

struct Api(Mutex<VecDeque<(&'static str, &'static str, String)>>);

impl HttpExchange for Api {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let (action, key, body) = self.0.lock().unwrap().pop_front().unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/");
        assert_eq!(
            request.header_value("Host"),
            Some("elasticloadbalancing.us-west-2.amazonaws.com")
        );
        assert_eq!(
            request.body,
            format!("Action={action}&Version=2015-12-01&{key}={ENCODED_ARN}").as_bytes()
        );
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: body.into_bytes(),
        })
    }

    fn protects_secrets(&self) -> bool {
        true
    }
}

fn scope() -> TargetGroupScope {
    TargetGroupScope {
        account: "123456789012".into(),
        region: "us-west-2".into(),
        arn: ARN.into(),
        visibility: Visibility::Complete,
        valid_until: Time(60),
    }
}

fn xml(action: &str, body: &str) -> String {
    format!(
        "<{action}Response xmlns=\"http://elasticloadbalancing.amazonaws.com/doc/2015-12-01/\"><{action}Result>{body}</{action}Result><ResponseMetadata><RequestId>fixture-observation-1</RequestId></ResponseMetadata></{action}Response>"
    )
}

fn group(arn: &str, kind: &str) -> (&'static str, &'static str, String) {
    (
        "DescribeTargetGroups",
        "TargetGroupArns.member.1",
        xml(
            "DescribeTargetGroups",
            &format!(
                "<TargetGroups><member><TargetGroupArn>{arn}</TargetGroupArn><TargetType>{kind}</TargetType><VpcId>vpc-12345678</VpcId><Protocol>HTTPS</Protocol><IpAddressType>ipv4</IpAddressType></member></TargetGroups>"
            ),
        ),
    )
}

fn health(targets: &[(&str, u16, &str, &str)]) -> (&'static str, &'static str, String) {
    let mut rows = String::new();
    for (address, port, zone, state) in targets {
        write!(rows, "<member><Target><Id>{address}</Id><Port>{port}</Port><AvailabilityZone>{zone}</AvailabilityZone></Target><TargetHealth><State>{state}</State></TargetHealth></member>").unwrap();
    }
    (
        "DescribeTargetHealth",
        "TargetGroupArn",
        xml(
            "DescribeTargetHealth",
            &format!("<TargetHealthDescriptions>{rows}</TargetHealthDescriptions>"),
        ),
    )
}

fn query() -> Query {
    Query {
        profile: Profile::TargetGroup,
        scope: [
            ("account".into(), "123456789012".into()),
            ("region".into(), "us-west-2".into()),
            ("arn".into(), ARN.into()),
        ]
        .into(),
        selector: json!({"space": "private", "target_type":"ip", "ports": [8443, 9443]}),
        family: Family::V4,
        port: Port::Reported,
        transport: Transport::Tcp,
        spaces: [(
            "private".into(),
            Space {
                ranges: vec!["10.42.1.0/24".parse().unwrap()],
                route_domain: Some(11),
            },
        )]
        .into(),
        minimum: 1,
        maximum: 8,
        required_ready: 1,
        allow_restricted_addresses: false,
    }
}

fn gather(selection: &Query, reader: &mut TargetGroupHttp<'_>) -> Result<EndpointSet, ReadError> {
    let mut registry = Registry::default();
    register(&mut registry).unwrap();
    let operation = OperationKey {
        contract: "std/endpoints@1".into(),
        operation: Profile::TargetGroup.operation().into(),
    };
    let binding = Binding {
        pin: "fixture/elasticloadbalancing@1".into(),
        source: "shop-origins".into(),
        purpose: "shop-origins".into(),
        scope: selection.scope.clone(),
        operations: [operation.clone()].into(),
    };
    let wire = selection.wire().unwrap();
    let question = registry
        .read(
            ReadRequest {
                operation,
                disposition: Disposition::Read,
                purpose: &binding.purpose,
                scope: &selection.scope,
                query: &wire,
            },
            &binding,
        )
        .unwrap();
    read(
        &question,
        selection,
        Limits { pages: 1, rows: 8 },
        Time(40),
        reader,
    )
}

#[test]
fn target_group_preserves_registration_port_and_drain_and_marks_zone_filters() {
    let healthy = ("10.42.1.5", 8443, "us-west-2a", "healthy");
    let draining = ("10.42.1.6", 9443, "us-west-2b", "unhealthy.draining");
    let api = Api(Mutex::new(
        [
            group(ARN, "ip"),
            health(&[draining, healthy, healthy]),
            group(ARN, "ip"),
            group(ARN, "ip"),
            health(&[healthy, draining]),
            group(ARN, "ip"),
        ]
        .into(),
    ));
    let call = Call::new();
    let mut reader = TargetGroupHttp::new(&call, &api, scope(), None).unwrap();
    let mut selected = query();
    let result = gather(&selected, &mut reader).unwrap();
    assert_eq!(result.generation, "fixture-observation-1");
    assert_eq!(result.coverage, Coverage::Complete);
    assert_eq!(result.members.len(), 2);
    assert!(result.ready(&selected, Time(40)));
    let (socket, member) = result.members.last_key_value().unwrap();
    assert_eq!(socket.port, 9443);
    assert_eq!(member.health, Health::Unhealthy);
    assert_eq!(member.lifecycle, Lifecycle::Terminating);
    selected.selector["zone"] = json!("us-west-2a");
    let filtered = gather(&selected, &mut reader).unwrap();
    assert_eq!(filtered.coverage, Coverage::Partial);
    assert_eq!(filtered.members.len(), 1);
    assert!(!filtered.ready(&selected, Time(40)));
    assert!(api.0.lock().unwrap().is_empty());
}

#[test]
fn target_group_rejects_foreign_arn_and_conflicting_targets_before_returning_a_page() {
    let healthy = ("10.42.1.5", 8443, "us-west-2a", "healthy");
    let conflict = ("10.42.1.5", 8443, "us-west-2a", "draining");
    let api = Api(Mutex::new(
        [
            group(
                &ARN.replace("targetgroup/shop/", "targetgroup/other/"),
                "ip",
            ),
            group(ARN, "ip"),
            health(&[healthy, conflict]),
        ]
        .into(),
    ));
    let call = Call::new();
    let mut reader = TargetGroupHttp::new(&call, &api, scope(), None).unwrap();
    let selected = query();
    assert!(matches!(
        gather(&selected, &mut reader),
        Err(ReadError::Source(SourceError::Denied))
    ));
    assert!(matches!(
        gather(&selected, &mut reader),
        Err(ReadError::Source(SourceError::Unsupported))
    ));
    assert!(api.0.lock().unwrap().is_empty());
}

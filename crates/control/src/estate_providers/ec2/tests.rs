// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::VecDeque, sync::Mutex};

use bigip_orchestrator::estate::{
    contracts::{Binding, Disposition, OperationKey, ReadRequest, Registry},
    endpoints::{EndpointSet, Limits, ReadError, Space, Transport, read, register},
    inventory::Coverage,
};
use serde_json::json;

use super::*;
use crate::{
    Problem,
    transport::{HttpReply, HttpRequest},
};

const ACCOUNT: &str = "123456789012";
const VPC: &str = "vpc-12345678";
const NAMESPACE: &str = "http://ec2.amazonaws.com/doc/2016-11-15/";

struct Api(Mutex<VecDeque<(&'static str, String)>>);

impl HttpExchange for Api {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let (action, data) = self.0.lock().unwrap().pop_front().unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/");
        assert_eq!(
            request.header_value("Host"),
            Some("ec2.us-west-2.amazonaws.com")
        );
        let body = std::str::from_utf8(&request.body).unwrap();
        let (operation, rest) = action.split_once(' ').unwrap_or((action, ""));
        assert!(body.starts_with(&format!("Action={operation}&Version=2016-11-15&")));
        if operation == "DescribeVpcs" {
            assert!(body.ends_with("&VpcId.1=vpc-12345678"), "{body}");
        } else {
            assert!(
                body.contains("&Filter.1.Name=vpc-id&Filter.1.Value.1=vpc-12345678"),
                "{body}"
            );
            assert!(
                body.contains("&Filter.2.Name=instance-state-name&Filter.2.Value.1=running"),
                "{body}"
            );
            if !rest.contains("instance-id") {
                assert!(
                    body.contains("&Filter.3.Name=tag%3AApplication&Filter.3.Value.1=shop"),
                    "{body}"
                );
            }
            assert!(body.ends_with(rest), "{body}");
        }
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: data.into_bytes(),
        })
    }

    fn protects_secrets(&self) -> bool {
        true
    }
}

fn scope() -> Ec2Scope {
    Ec2Scope {
        account: ACCOUNT.into(),
        region: "us-west-2".into(),
        vpc: VPC.into(),
        visibility: Visibility::Complete,
        valid_until: Time(60),
    }
}

fn selection() -> Query {
    Query {
        profile: Profile::Ec2,
        scope: [
            ("account".into(), ACCOUNT.into()),
            ("region".into(), "us-west-2".into()),
            ("vpc".into(), VPC.into()),
        ]
        .into(),
        selector: json!({
            "space":"backend", "state":"running", "interface":{"type":"index", "index":0},
            "address":{"type":"primary_private"}, "instances":{"type":"tags", "tags":{"Application":"shop"}},
        }),
        family: Family::V4,
        port: Port::Fixed(8443),
        transport: Transport::Tcp,
        spaces: [(
            "backend".into(),
            Space {
                ranges: vec!["10.42.1.0/24".parse().unwrap()],
                route_domain: Some(11),
            },
        )]
        .into(),
        minimum: 1,
        maximum: 4,
        required_ready: 0,
        allow_restricted_addresses: false,
    }
}

fn xml(action: &str, body: &str) -> String {
    format!("<{action}Response xmlns=\"{NAMESPACE}\">{body}</{action}Response>")
}

fn vpc(owner: &str) -> (&'static str, String) {
    (
        "DescribeVpcs",
        xml(
            "DescribeVpcs",
            &format!(
                "<vpcSet><item><vpcId>{VPC}</vpcId><ownerId>{owner}</ownerId><state>available</state></item></vpcSet>"
            ),
        ),
    )
}

fn instances(request: &str, continuation: Option<&str>, row: bool) -> String {
    let items = if row {
        r"<item><reservationId>r-87654321</reservationId><ownerId>123456789012</ownerId>
          <instancesSet><item><instanceId>i-12345678</instanceId><vpcId>vpc-12345678</vpcId>
            <instanceState><name>running</name></instanceState><placement><availabilityZone>us-west-2b</availabilityZone></placement>
            <tagSet><item><key>Application</key><value>shop</value></item></tagSet>
            <networkInterfaceSet><item><networkInterfaceId>eni-12345678</networkInterfaceId><vpcId>vpc-12345678</vpcId>
              <ownerId>123456789012</ownerId><status>in-use</status><attachment><attachmentId>eni-attach-12345678</attachmentId>
              <deviceIndex>0</deviceIndex><status>attached</status></attachment>
              <privateIpAddressesSet><item><privateIpAddress>10.42.1.21</privateIpAddress><primary>true</primary>
              <association><publicIp>192.0.2.21</publicIp></association></item></privateIpAddressesSet>
            </item></networkInterfaceSet>
          </item></instancesSet></item>"
    } else {
        ""
    };
    let next = continuation.map_or_else(String::new, |token| {
        format!("<nextToken>{token}</nextToken>")
    });
    xml(
        "DescribeInstances",
        &format!("<requestId>{request}</requestId><reservationSet>{items}</reservationSet>{next}"),
    )
}

fn read_query(
    query: &Query,
    reader: &mut Ec2Http<'_>,
    pages: usize,
) -> Result<EndpointSet, ReadError> {
    let mut registry = Registry::default();
    register(&mut registry).unwrap();
    let operation = OperationKey {
        contract: "std/endpoints@1".into(),
        operation: Profile::Ec2.operation().into(),
    };
    let binding = Binding {
        pin: "fixture/amazon-ec2@1".into(),
        source: "shop-east".into(),
        purpose: "shop-origins".into(),
        scope: query.scope.clone(),
        operations: [operation.clone()].into(),
    };
    let wire = query.wire().unwrap();
    let question = registry
        .read(
            ReadRequest {
                operation,
                disposition: Disposition::Read,
                purpose: &binding.purpose,
                scope: &query.scope,
                query: &wire,
            },
            &binding,
        )
        .unwrap();
    read(
        &question,
        query,
        Limits { pages, rows: 20 },
        Time(40),
        reader,
    )
}

#[test]
fn ec2_follows_opaque_pages_and_preserves_private_attachment_and_observation() {
    let api = Api(Mutex::new(
        [
            vpc(ACCOUNT),
            (
                "DescribeInstances",
                instances("first-request", Some("second/?&amp;="), true),
            ),
            (
                "DescribeInstances &NextToken=second%2F%3F%26%3D",
                instances("second-request", None, false),
            ),
            vpc(ACCOUNT),
        ]
        .into(),
    ));
    let call = Call::new();
    let mut reader = Ec2Http::new(&call, &api, scope()).unwrap();
    let observed = read_query(&selection(), &mut reader, 2).unwrap();
    assert_eq!(observed.coverage, Coverage::Complete);
    assert_eq!(observed.generation, "first-request");
    let (socket, member) = observed.members.first_key_value().unwrap();
    assert_eq!(socket.address.to_string(), "10.42.1.21");
    assert_eq!(socket.route_domain, Some(11));
    assert_eq!(socket.port, 8443);
    assert_eq!(member.health, Health::Unknown);
    let entity = member.identities.first().unwrap();
    assert_eq!(entity.id, "i-12345678");
    assert_eq!(entity.incarnation, "r-87654321");
    assert_eq!(entity.attachment, "eni-12345678/eni-attach-12345678");
    assert!(api.0.lock().unwrap().is_empty());
}

#[test]
fn ec2_denies_foreign_vpc_owners_and_withholds_repeated_instances() {
    let api = Api(Mutex::new(
        [
            vpc("123456789013"),
            vpc(ACCOUNT),
            (
                "DescribeInstances",
                instances("first-request", Some("second"), true),
            ),
            (
                "DescribeInstances &NextToken=second",
                instances("second-request", None, true),
            ),
        ]
        .into(),
    ));
    let call = Call::new();
    let mut reader = Ec2Http::new(&call, &api, scope()).unwrap();
    let selected = selection();
    assert!(matches!(
        read_query(&selected, &mut reader, 2),
        Err(ReadError::Source(SourceError::Denied))
    ));
    assert!(matches!(
        read_query(&selected, &mut reader, 2),
        Err(ReadError::Source(SourceError::Unsupported))
    ));
    assert!(api.0.lock().unwrap().is_empty());
}

#[test]
fn ec2_resolves_only_the_requested_instance_target_in_its_vpc() {
    let api = Api(Mutex::new(
        [
            vpc(ACCOUNT),
            (
                "DescribeInstances &Filter.3.Name=instance-id&Filter.3.Value.1=i-12345678",
                instances("target-lookup", None, true),
            ),
            vpc(ACCOUNT),
        ]
        .into(),
    ));
    let call = Call::new();
    let reader = Ec2Http::new(&call, &api, scope()).unwrap();
    let observed = reader
        .target("i-12345678", &selection(), "backend", 9443)
        .unwrap();
    assert_eq!(observed.entity.id, "i-12345678");
    assert_eq!(observed.socket.port, 9443);
    assert_eq!(observed.socket.address.to_string(), "10.42.1.21");
    assert!(api.0.lock().unwrap().is_empty());
}

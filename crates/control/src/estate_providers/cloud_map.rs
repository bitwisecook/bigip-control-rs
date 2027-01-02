// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded AWS Cloud Map instance registration reads.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    net::IpAddr,
};

use bigip_orchestrator::estate::{
    contracts::ReadQuestion,
    definitions::Digest,
    endpoints::{
        Entity, Family, Health, Lifecycle, Page, Port, Profile, Query, Reader, Row, Socket,
        SourceError, Visibility,
    },
    inventory::Time,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{label, read_http};
use crate::{
    Call,
    transport::{HttpExchange, HttpRequest},
};

/// The exact commercial AWS scope and registration identity of a reader.
#[derive(Clone, Debug)]
pub struct CloudMapScope {
    pub account: String,
    pub region: String,
    pub namespace_id: String,
    pub namespace_http_name: String,
    pub service_id: String,
    pub service_name: String,
    /// A registration attribute that changes when the provider reuses an
    /// instance ID for another incarnation.
    pub incarnation_attribute: String,
    pub visibility: Visibility,
    pub valid_until: Time,
}

/// A Cloud Map reader over a protected, service-specific AWS exchange. The
/// exchange pins the regional service endpoint and signs requests using the
/// configured AWS credentials. The reader sends only scoped read operations.
/// Membership and declared ports are independent of health.
pub struct CloudMapHttp<'a> {
    call: &'a Call,
    management: &'a dyn HttpExchange,
    discovery: &'a dyn HttpExchange,
    scope: CloudMapScope,
}

impl fmt::Debug for CloudMapHttp<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("CloudMapHttp")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl<'a> CloudMapHttp<'a> {
    /// Bind the authenticated regional management and discovery routes to one
    /// namespace and service through their respective signed endpoints.
    ///
    /// # Errors
    /// The exchange is unprotected or the supplied native scope is invalid.
    pub fn new(
        call: &'a Call,
        management: &'a dyn HttpExchange,
        discovery: &'a dyn HttpExchange,
        scope: CloudMapScope,
    ) -> Result<Self, SourceError> {
        let id = |value: &str, prefix: &str| {
            value.strip_prefix(prefix).is_some_and(|id| {
                !id.is_empty()
                    && id.len() <= 63
                    && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
        };
        if !management.protects_secrets()
            || !discovery.protects_secrets()
            || scope.account.len() != 12
            || !scope.account.bytes().all(|byte| byte.is_ascii_digit())
            || !label(&scope.region)
            || !id(&scope.namespace_id, "ns-")
            || !id(&scope.service_id, "srv-")
            || !attribute_name(&scope.namespace_http_name)
            || !attribute_name(&scope.service_name)
            || !attribute_name(&scope.incarnation_attribute)
        {
            return Err(SourceError::Denied);
        }
        Ok(Self {
            call,
            management,
            discovery,
            scope,
        })
    }

    fn arn(&self, kind: &str, id: &str) -> String {
        format!(
            "arn:aws:servicediscovery:{}:{}:{kind}/{id}",
            self.scope.region, self.scope.account
        )
    }

    fn read<T: serde::de::DeserializeOwned>(
        &self,
        action: &str,
        body: &Value,
    ) -> Result<T, SourceError> {
        let target = format!("Route53AutoNaming_v20170314.{action}");
        let (endpoint, exchange) = if action == "DiscoverInstancesRevision" {
            ("data-servicediscovery", self.discovery)
        } else {
            ("servicediscovery", self.management)
        };
        let host = format!("{endpoint}.{}.amazonaws.com", self.scope.region);
        let mut request = HttpRequest::new("POST", "/")
            .header("Host", host)
            .header("Content-Type", "application/x-amz-json-1.1")
            .header("X-Amz-Target", target);
        request.body = body.to_string().into_bytes();
        let reply = read_http(self.call, exchange, &request)?;
        if reply.body.len() > 2 * 1024 * 1024 {
            return Err(SourceError::Unsupported);
        }
        serde_json::from_slice(&reply.body).map_err(|_| SourceError::Unsupported)
    }

    fn verify_service(&self) -> Result<(), SourceError> {
        let id = &self.scope.service_id;
        let arn = self.arn("service", id);
        let result: Value = self.read("GetService", &json!({"Id": arn}))?;
        let service = &result["Service"];
        if service["Id"] != *id
            || service["Arn"] != arn
            || service["NamespaceId"] != self.scope.namespace_id
            || service["Name"] != self.scope.service_name
            || !self.owns(service["ResourceOwner"].as_str())
        {
            return Err(SourceError::Denied);
        }
        Ok(())
    }

    fn owns(&self, reported: Option<&str>) -> bool {
        // AWS can omit ResourceOwner on resources owned by the caller.
        reported.is_none_or(|account| account == self.scope.account)
    }

    fn revision(&self) -> Result<u64, SourceError> {
        let result: Value = self.read(
            "DiscoverInstancesRevision",
            &json!({
                "NamespaceName": self.scope.namespace_http_name,
                "ServiceName": self.scope.service_name,
                "OwnerAccount": self.scope.account,
            }),
        )?;
        result["InstancesRevision"]
            .as_u64()
            .ok_or(SourceError::Unsupported)
    }

    fn instances(
        &self,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<(u64, Instances), SourceError> {
        let namespace_id = &self.scope.namespace_id;
        let namespace_arn = self.arn("namespace", namespace_id);
        let result: Value = self.read("GetNamespace", &json!({"Id": namespace_arn}))?;
        let namespace = &result["Namespace"];
        if namespace["Id"] != *namespace_id
            || namespace["Arn"] != namespace_arn
            || !self.owns(namespace["ResourceOwner"].as_str())
            || namespace["Properties"]["HttpProperties"]["HttpName"]
                != self.scope.namespace_http_name
        {
            return Err(SourceError::Denied);
        }
        self.verify_service()?;
        let before = self.revision()?;
        let mut request = json!({"ServiceId": self.arn("service", &self.scope.service_id), "MaxResults": max_rows});
        if let Some(next) = next {
            request["NextToken"] = next.into();
        }
        let found: Instances = self.read("ListInstances", &request)?;
        if !self.owns(found.resource_owner.as_deref()) {
            return Err(SourceError::Denied);
        }
        if found.instances.len() > max_rows
            || !bounded_token(found.next_token.as_deref())
            || before != self.revision()?
        {
            return Err(SourceError::Unsupported);
        }
        self.verify_service()?;
        Ok((before, found))
    }

    fn rows(
        &self,
        query: &Query,
        selector: &Selector,
        instances: Vec<Instance>,
        revision: u64,
    ) -> Result<Vec<Row>, SourceError> {
        let space = query
            .spaces
            .get(&selector.space)
            .ok_or(SourceError::Denied)?;
        let mut ids = BTreeSet::new();
        let mut rows = Vec::new();
        for instance in instances {
            let id = instance.id;
            if !attribute_name(&id) || !ids.insert(id.clone()) {
                return Err(SourceError::Unsupported);
            }
            if selector
                .attributes
                .iter()
                .any(|(key, value)| instance.attributes.get(key) != Some(value))
            {
                continue;
            }
            let address_key = match query.family {
                Family::V4 => "AWS_INSTANCE_IPV4",
                Family::V6 => "AWS_INSTANCE_IPV6",
            };
            let Some(address) = instance.attributes.get(address_key) else {
                continue;
            };
            let address: IpAddr = address.parse().map_err(|_| SourceError::Unsupported)?;
            if address.is_ipv6() != (query.family == Family::V6) {
                return Err(SourceError::Unsupported);
            }
            let port = match query.port {
                Port::Fixed(port) => port,
                Port::Reported => instance
                    .attributes
                    .get("AWS_INSTANCE_PORT")
                    .and_then(|port| port.parse().ok())
                    .filter(|port| *port != 0)
                    .ok_or(SourceError::Unsupported)?,
            };
            let incarnation = instance
                .attributes
                .get(&self.scope.incarnation_attribute)
                .filter(|value| attribute_name(value))
                .ok_or(SourceError::Unsupported)?;
            let evidence = Digest::of(
                "estate.cloud-map-registration",
                &(
                    &self.scope.service_id,
                    &id,
                    incarnation,
                    revision,
                    address,
                    port,
                ),
            )
            .map_err(|_| SourceError::Unsupported)?
            .to_string();
            rows.push(Row {
                entity: Entity {
                    id,
                    incarnation: incarnation.clone(),
                    attachment: self.scope.service_id.clone(),
                },
                socket: Socket {
                    space: selector.space.clone(),
                    route_domain: space.route_domain,
                    address,
                    port,
                    transport: query.transport,
                },
                health: Health::Unknown,
                lifecycle: Lifecycle::Serving,
                site: query.scope.get("site").cloned(),
                zone: instance
                    .attributes
                    .get("AVAILABILITY_ZONE")
                    .filter(|zone| attribute_name(zone))
                    .cloned(),
                priority: None,
                weight: None,
                evidence,
            });
        }
        Ok(rows)
    }
}

impl Reader for CloudMapHttp<'_> {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        let binding = question.binding();
        if query.profile != Profile::CloudMap
            || binding.scope != query.scope
            || [
                ("account", &self.scope.account),
                ("region", &self.scope.region),
                ("namespace", &self.scope.namespace_id),
                ("service", &self.scope.service_id),
            ]
            .iter()
            .any(|(name, value)| query.scope.get(*name) != Some(*value))
        {
            return Err(SourceError::Denied);
        }
        let selector: Selector =
            serde_json::from_value(query.selector.clone()).map_err(|_| SourceError::Unsupported)?;
        if !bounded_token(next)
            || max_rows == 0
            || !query.spaces.contains_key(&selector.space)
            || selector
                .attributes
                .iter()
                .any(|(key, value)| !attribute_name(key) || value.len() > 1024)
        {
            return Err(SourceError::Unsupported);
        }
        let (revision, found) = self.instances(next, max_rows.min(100))?;
        let rows = self.rows(query, &selector, found.instances, revision)?;
        let visibility =
            if selector.attributes.is_empty() || self.scope.visibility == Visibility::Partial {
                self.scope.visibility
            } else {
                Visibility::Filtered
            };
        Ok(Page {
            source: binding.source.clone(),
            pin: binding.pin.clone(),
            scope: binding.scope.clone(),
            query: identity,
            generation: revision.to_string(),
            visibility,
            valid_until: self.scope.valid_until,
            next: found.next_token,
            rows,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selector {
    space: String,
    #[serde(default)]
    attributes: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Instances {
    instances: Vec<Instance>,
    next_token: Option<String>,
    resource_owner: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Instance {
    id: String,
    attributes: BTreeMap<String, String>,
}

fn attribute_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._:".contains(&byte))
}

fn bounded_token(value: Option<&str>) -> bool {
    value.is_none_or(|value| {
        !value.is_empty() && value.len() <= 4096 && !value.chars().any(char::is_control)
    })
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use bigip_orchestrator::estate::{
        contracts::{Binding, Disposition, OperationKey, ReadRequest, Registry},
        endpoints::{Limits, Space, Transport, read, register},
        inventory::Coverage,
    };

    use super::*;
    use crate::{Problem, transport::HttpReply};

    struct Exchange {
        endpoint: &'static str,
        replies: Mutex<VecDeque<(&'static str, Value, Value)>>,
    }

    impl HttpExchange for Exchange {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let (action, sent, returned) = self.replies.lock().unwrap().pop_front().unwrap();
            assert_eq!(request.method, "POST");
            assert_eq!(request.path, "/");
            assert_eq!(request.header_value("Host"), Some(self.endpoint));
            assert_eq!(
                request.header_value("Content-Type"),
                Some("application/x-amz-json-1.1")
            );
            let target = format!("Route53AutoNaming_v20170314.{action}");
            assert_eq!(request.header_value("X-Amz-Target"), Some(target.as_str()));
            assert_eq!(
                serde_json::from_slice::<Value>(&request.body).unwrap(),
                sent
            );
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: serde_json::to_vec(&returned).unwrap(),
            })
        }

        fn protects_secrets(&self) -> bool {
            true
        }
    }

    fn scope() -> CloudMapScope {
        CloudMapScope {
            account: "123456789012".into(),
            region: "us-west-2".into(),
            namespace_id: "ns-lab123".into(),
            namespace_http_name: "test.example".into(),
            service_id: "srv-lab456".into(),
            service_name: "shop".into(),
            incarnation_attribute: "instance-epoch".into(),
            visibility: Visibility::Complete,
            valid_until: Time(60),
        }
    }

    fn namespace() -> (&'static str, Value, Value) {
        let arn = "arn:aws:servicediscovery:us-west-2:123456789012:namespace/ns-lab123";
        (
            "GetNamespace",
            json!({"Id":arn}),
            json!({"Namespace":{"Arn":arn,"Id":"ns-lab123","Properties":{"HttpProperties":{"HttpName":"test.example"}}}}),
        )
    }

    fn service() -> (&'static str, Value, Value) {
        let arn = "arn:aws:servicediscovery:us-west-2:123456789012:service/srv-lab456";
        (
            "GetService",
            json!({"Id":arn}),
            json!({"Service":{"Arn":arn,"Id":"srv-lab456","NamespaceId":"ns-lab123","Name":"shop"}}),
        )
    }

    fn revisions(other: u64) -> Exchange {
        let request = json!({"NamespaceName":"test.example","ServiceName":"shop","OwnerAccount":"123456789012"});
        Exchange {
            endpoint: "data-servicediscovery.us-west-2.amazonaws.com",
            replies: Mutex::new(
                [
                    (
                        "DiscoverInstancesRevision",
                        request.clone(),
                        json!({"InstancesRevision":81}),
                    ),
                    (
                        "DiscoverInstancesRevision",
                        request,
                        json!({"InstancesRevision":other}),
                    ),
                ]
                .into(),
            ),
        }
    }

    fn list(next: Option<&str>, rows: u32) -> (&'static str, Value, Value) {
        let mut body = json!({"ServiceId":"arn:aws:servicediscovery:us-west-2:123456789012:service/srv-lab456", "MaxResults":rows});
        if let Some(next) = next {
            body["NextToken"] = next.into();
        }
        (
            "ListInstances",
            body,
            json!({"Instances":[{"Id":"instance-1","Attributes":{"instance-epoch":"boot-1","AWS_INSTANCE_IPV4":"192.0.2.6","AWS_INSTANCE_PORT":"8443"}}],"NextToken":"token/?&="}),
        )
    }

    #[test]
    fn cloud_map_pins_the_arn_and_preserves_a_native_page_token() {
        let mut last = list(Some("token/?&="), 24);
        last.2 = json!({"Instances":[]});
        let management = Exchange {
            endpoint: "servicediscovery.us-west-2.amazonaws.com",
            replies: Mutex::new(
                [
                    namespace(),
                    service(),
                    list(None, 25),
                    service(),
                    namespace(),
                    service(),
                    last,
                    service(),
                ]
                .into(),
            ),
        };
        let discovery = revisions(81);
        discovery
            .replies
            .lock()
            .unwrap()
            .extend(revisions(81).replies.into_inner().unwrap());
        let call = Call::new();
        let mut provider = CloudMapHttp::new(&call, &management, &discovery, scope()).unwrap();
        let query = Query {
            profile: Profile::CloudMap,
            scope: [
                ("account".into(), "123456789012".into()),
                ("region".into(), "us-west-2".into()),
                ("namespace".into(), "ns-lab123".into()),
                ("service".into(), "srv-lab456".into()),
            ]
            .into(),
            selector: json!({"space": "private"}),
            family: Family::V4,
            port: Port::Reported,
            transport: Transport::Tcp,
            spaces: [(
                "private".into(),
                Space {
                    ranges: vec!["192.0.2.0/24".parse().unwrap()],
                    route_domain: Some(9),
                },
            )]
            .into(),
            minimum: 1,
            maximum: 25,
            required_ready: 0,
            allow_restricted_addresses: false,
        };
        let mut registry = Registry::default();
        register(&mut registry).unwrap();
        let operation = OperationKey {
            contract: "std/endpoints@1".into(),
            operation: query.profile.operation().into(),
        };
        let binding = Binding {
            pin: "fixture/cloud-map@1".into(),
            source: "shop-registrations".into(),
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
        let result = read(
            &question,
            &query,
            Limits { pages: 2, rows: 25 },
            Time(40),
            &mut provider,
        )
        .unwrap();
        assert_eq!(result.generation, "81");
        assert_eq!(result.coverage, Coverage::Complete);
        assert_eq!(result.members.len(), 1);
        let (socket, member) = result.members.first_key_value().unwrap();
        let entity = member.identities.first().unwrap();
        assert_eq!(entity.id, "instance-1");
        assert_eq!(entity.incarnation, "boot-1");
        assert_eq!(socket.port, 8443);
        assert_eq!(socket.route_domain, Some(9));
        assert_eq!(member.health, Health::Unknown);
        let mut newer = result.clone();
        newer.generation = "82".into();
        assert!(newer.permits_removal(&result, None, &query, Time(40)));
        assert!(!result.permits_removal(&newer, None, &query, Time(40)));
        assert_eq!(management.replies.lock().unwrap().len(), 0);
        assert_eq!(discovery.replies.lock().unwrap().len(), 0);
    }

    #[test]
    fn cloud_map_withholds_pages_on_identity_or_membership_changes() {
        let mut changed_scope = service();
        changed_scope.2["Service"]["NamespaceId"] = json!("ns-foreign");
        let management = Exchange {
            endpoint: "servicediscovery.us-west-2.amazonaws.com",
            replies: Mutex::new(
                [
                    namespace(),
                    changed_scope,
                    namespace(),
                    service(),
                    list(None, 25),
                ]
                .into(),
            ),
        };
        let discovery = revisions(82);
        let call = Call::new();
        let provider = CloudMapHttp::new(&call, &management, &discovery, scope()).unwrap();
        assert!(matches!(
            provider.instances(None, 25),
            Err(SourceError::Denied)
        ));
        assert_eq!(discovery.replies.lock().unwrap().len(), 2);
        assert!(matches!(
            provider.instances(None, 25),
            Err(SourceError::Unsupported)
        ));
        assert_eq!(management.replies.lock().unwrap().len(), 0);
        assert_eq!(discovery.replies.lock().unwrap().len(), 0);
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, VecDeque};

use bigip_estate::{
    contracts::{Binding, Disposition, OperationKey, ReadQuestion, ReadRequest, Registry},
    definitions::Digest,
    endpoints::{
        EndpointSet, Entity, Family, Health, Lifecycle, Limits, LiteralReader, Page, Port, Profile,
        Query, ReadError, Reader, Row, Socket, SourceError, Space, Transport, Visibility, read,
        register,
    },
    inventory::{Coverage, Time},
};
use serde_json::json;

#[path = "estate_endpoints/consul.rs"]
mod consul;

#[path = "estate_endpoints/docker.rs"]
mod docker;

#[path = "estate_endpoints/kubernetes.rs"]
mod kubernetes;

#[path = "estate_endpoints/netbox.rs"]
mod netbox;

struct Response {
    generation: &'static str,
    visibility: Visibility,
    cursor: Option<&'static str>,
    rows: Vec<Row>,
}

#[derive(Default)]
struct Source {
    replies: VecDeque<Result<Response, SourceError>>,
    calls: Vec<Option<String>>,
}

impl Reader for Source {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        selection: &Query,
        query: Digest,
        next: Option<&str>,
        _: usize,
    ) -> Result<Page, SourceError> {
        assert_eq!(question.query(), &selection.wire().unwrap());
        self.calls.push(next.map(str::to_owned));
        let reply = self.replies.pop_front().unwrap()?;
        let binding = question.binding();
        Ok(Page {
            source: binding.source.clone(),
            pin: binding.pin.clone(),
            scope: binding.scope.clone(),
            query,
            generation: reply.generation.into(),
            visibility: reply.visibility,
            valid_until: Time(20),
            next: reply.cursor.map(str::to_owned),
            rows: reply.rows,
        })
    }
}

fn query(profile: Profile, keys: &[&str], site: &str) -> Query {
    let mut scope: BTreeMap<_, _> = keys
        .iter()
        .map(|key| ((*key).into(), format!("fixture-{key}")))
        .collect();
    scope.insert("site".into(), site.into());
    let prefix = if site == "east" {
        "10.42.1.0/24"
    } else {
        "10.43.1.0/24"
    };
    Query {
        profile,
        scope,
        selector: json!({"application":"shop"}),
        family: Family::V4,
        port: Port::Fixed(8080),
        transport: Transport::Tcp,
        spaces: BTreeMap::from([(
            site.into(),
            Space {
                ranges: vec![prefix.parse().unwrap()],
                route_domain: Some(11),
            },
        )]),
        minimum: 1,
        maximum: 10,
        required_ready: 1,
        allow_restricted_addresses: false,
    }
}

fn row(profile: Profile, site: &str, host: u8, id: &str) -> Row {
    let region = if site == "east" { 42 } else { 43 };
    Row {
        entity: Entity {
            id: id.into(),
            incarnation: "1".into(),
            attachment: format!("interface-{id}"),
        },
        socket: Socket {
            address: format!("10.{region}.1.{host}").parse().unwrap(),
            space: site.into(),
            route_domain: Some(11),
            port: 8080,
            transport: Transport::Tcp,
        },
        site: Some(site.into()),
        zone: None,
        evidence: format!("proof-{id}"),
        health: Health::Ready,
        lifecycle: Lifecycle::Serving,
        priority: (profile == Profile::Srv).then_some(10),
        weight: (profile == Profile::Srv).then_some(20),
    }
}

fn response(generation: &'static str, rows: Vec<Row>) -> Response {
    Response {
        generation,
        visibility: Visibility::Complete,
        cursor: None,
        rows,
    }
}

fn read_with(
    query: &Query,
    source: &mut impl Reader,
    pages: usize,
) -> Result<EndpointSet, ReadError> {
    let mut registry = Registry::default();
    register(&mut registry).unwrap();
    let operation = OperationKey {
        contract: "std/endpoints@1".into(),
        operation: query.profile.operation().into(),
    };
    let binding = Binding {
        pin: format!("fixture/{}@1", query.profile.operation()),
        source: "approved-source".into(),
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
        Time(12),
        source,
    )
}

#[test]
fn every_profile_is_bounded_and_neither_reordering_nor_an_alias_changes_capacity() {
    for (profile, keys) in [
        (Profile::Literal, &[][..]),
        (Profile::Dns, &["view", "vantage"]),
        (Profile::Srv, &["view", "vantage"]),
        (Profile::Ec2, &["account", "region", "vpc"]),
        (Profile::TargetGroup, &["account", "region", "arn"]),
        (
            Profile::CloudMap,
            &["account", "region", "namespace", "service"],
        ),
        (Profile::Docker, &["engine", "network"]),
        (Profile::NetBox, &["instance", "tenant", "site", "vrf"]),
        (Profile::Consul, &["instance", "datacentre", "service"]),
        (
            Profile::EndpointSlice,
            &["cluster", "namespace", "service-uid"],
        ),
        (
            Profile::Directory,
            &["namespace", "service", "environment", "site"],
        ),
    ] {
        let query = query(profile, keys, "east");
        let a = row(profile, "east", 21, "a");
        let b = row(profile, "east", 22, "b");
        let alias = row(profile, "east", 21, "a-alias");
        let original = [a.clone(), b.clone(), alias.clone()];
        let mut source = Source {
            replies: VecDeque::from([
                Ok(Response {
                    cursor: Some("more"),
                    ..response("g1", vec![b, alias])
                }),
                Ok(response("g1", vec![a])),
            ]),
            calls: Vec::new(),
        };
        assert_eq!(source.calls, [] as [Option<String>; 0]);
        let paged = read_with(&query, &mut source, 2).unwrap();
        assert_eq!(source.calls, [None, Some("more".into())]);
        assert!(paged.ready(&query, Time(14)));
        assert_eq!(paged.members.len(), 2);
        assert_eq!(paged.members.values().next().unwrap().identities.len(), 2);
        let mut reversed = Source {
            replies: VecDeque::from([Ok(response("g1", original.into_iter().rev().collect()))]),
            calls: Vec::new(),
        };
        let other = read_with(&query, &mut reversed, 2).unwrap();
        assert_eq!(paged, other);
    }
}

#[test]
fn uncertain_denied_conflicting_or_repeated_pages_cannot_remove_any_endpoint() {
    let query = query(
        Profile::EndpointSlice,
        &["cluster", "namespace", "service-uid"],
        "west",
    );
    let member = row(query.profile, "west", 22, "target-pod");
    let mut source = Source {
        replies: VecDeque::from([Ok(response("g1", vec![member.clone()]))]),
        calls: Vec::new(),
    };
    let prior = read_with(&query, &mut source, 1).unwrap();
    let partial = Response {
        visibility: Visibility::Filtered,
        ..response("g2", vec![member.clone()])
    };
    let budget = Response {
        cursor: Some("another-page"),
        ..response("g3", vec![member.clone()])
    };
    for incomplete in [partial, budget] {
        source.replies.push_back(Ok(incomplete));
        let cut = read_with(&query, &mut source, 1).unwrap();
        assert_eq!(cut.coverage, Coverage::Partial);
        assert!(!cut.permits_removal(&prior, None, &query, Time(12)));
    }
    source.replies.push_back(Err(SourceError::Denied));
    assert!(matches!(
        read_with(&query, &mut source, 1),
        Err(ReadError::Source(_))
    ));
    for generation in ["g1", "new-generation"] {
        source.replies.extend([
            Ok(Response {
                cursor: Some("repeat"),
                ..response("g1", vec![member.clone()])
            }),
            Ok(Response {
                cursor: Some("repeat"),
                ..response(generation, Vec::new())
            }),
        ]);
        assert!(matches!(
            read_with(&query, &mut source, 2),
            Err(ReadError::Generation)
        ));
    }
    let conflict = Row {
        health: Health::Unhealthy,
        ..member.clone()
    };
    source
        .replies
        .push_back(Ok(response("g4", vec![member, conflict])));
    assert!(matches!(
        read_with(&query, &mut source, 1),
        Err(ReadError::Row)
    ));
}

#[test]
fn ec2_replacement_needs_independent_observation_and_stays_within_its_site() {
    let east_query = query(Profile::Ec2, &["account", "region", "vpc"], "east");
    let west_query = query(Profile::Ec2, &["account", "region", "vpc"], "west");
    let old = row(Profile::Ec2, "east", 21, "i-east");
    let replacement = row(Profile::Ec2, "east", 23, "i-east");
    let reused_socket = row(Profile::Ec2, "east", 23, "i-other");
    let unaffected = row(Profile::Ec2, "west", 25, "i-west");
    let mut source = Source {
        replies: VecDeque::from([
            Ok(response("a", vec![old])),
            Ok(response("b", vec![replacement.clone()])),
            Ok(response("c", vec![replacement])),
            Ok(response("d", vec![reused_socket])),
            Ok(response("a", vec![unaffected.clone()])),
            Ok(response("z", vec![unaffected])),
        ]),
        calls: Vec::new(),
    };
    let prior = read_with(&east_query, &mut source, 1).unwrap();
    let changed = read_with(&east_query, &mut source, 1).unwrap();
    let corroborated = read_with(&east_query, &mut source, 1).unwrap();
    let other_identity = read_with(&east_query, &mut source, 1).unwrap();
    assert_ne!(prior.members.keys().next(), changed.members.keys().next());
    assert_eq!(
        prior.members.values().next().unwrap().identities,
        changed.members.values().next().unwrap().identities
    );
    assert!(!changed.permits_removal(&prior, Some(&changed), &east_query, Time(12)));
    assert!(changed.permits_removal(&prior, Some(&corroborated), &east_query, Time(12)));
    assert!(!changed.permits_removal(&prior, Some(&other_identity), &east_query, Time(12)));
    assert!(!changed.ready(&west_query, Time(12)));
    let before = read_with(&west_query, &mut source, 1).unwrap();
    let after = read_with(&west_query, &mut source, 1).unwrap();
    assert_eq!(before.members, after.members);
    assert_eq!(source.calls.len(), 6);
}

#[test]
fn endpoint_capacity_excludes_inactive_and_terminating_registrations() {
    let mut desired = query(Profile::Ec2, &["account", "region", "vpc"], "east");
    desired.minimum = 2;
    desired.required_ready = 0;
    let serving = row(Profile::Ec2, "east", 21, "i-live");
    let mut inactive = row(Profile::Ec2, "east", 22, "i-inactive");
    inactive.lifecycle = Lifecycle::Inactive;
    let mut terminating = row(Profile::Ec2, "east", 23, "i-terminating");
    terminating.lifecycle = Lifecycle::Terminating;
    let mut source = Source::default();
    source
        .replies
        .push_back(Ok(response("1", vec![serving, inactive, terminating])));
    let reported = read_with(&desired, &mut source, 1).unwrap();
    assert_eq!(reported.members.len(), 3);
    assert!(!reported.ready(&desired, Time(12)));
}

#[test]
fn pinned_literals_supply_exact_members_and_never_report_service_health() {
    let mut desired = query(Profile::Literal, &[], "east");
    let one = row(Profile::Literal, "east", 3, "ignored").socket;
    let two = row(Profile::Literal, "east", 7, "ignored").socket;
    desired.selector = json!([two, one]);
    let mut literal = LiteralReader {
        valid_until: Time(20),
    };
    let first = read_with(&desired, &mut literal, 1).unwrap();
    assert_eq!(first.members.keys().collect::<Vec<_>>(), vec![&one, &two]);
    assert_eq!(first.coverage, Coverage::Complete);
    assert!(!first.ready(&desired, Time(12)));
    desired.required_ready = 0;
    let first = read_with(&desired, &mut literal, 1).unwrap();
    assert!(first.ready(&desired, Time(12)));
    desired.selector = json!([one]);
    let second = read_with(&desired, &mut literal, 1).unwrap();
    assert!(!second.permits_removal(&first, None, &desired, Time(12)));
    desired.selector[0]["port"] = json!(9999);
    assert!(matches!(
        read_with(&desired, &mut literal, 1),
        Err(ReadError::Row)
    ));
}

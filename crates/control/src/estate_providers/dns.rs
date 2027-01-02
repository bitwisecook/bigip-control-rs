// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded address resolution through one authenticated DNS-over-HTTPS view.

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
        SourceError, Transport, Visibility,
    },
    inventory::Time,
};
use hickory_proto::{
    op::{Message, MessageType, OpCode, Query as Question, ResponseCode},
    rr::{DNSClass, Name, RData, RecordType},
    serialize::binary::{BinDecodable, BinDecoder},
};
use serde::{Deserialize, Serialize};

use super::read_http;
use crate::{
    Call,
    transport::{HttpExchange, HttpReply, HttpRequest},
};

const MEDIA: &str = "application/dns-message";
const MAX_ALIASES: u8 = 8;
const MAX_SERVICE_TARGETS: usize = 16;

/// One exact record selection and its resolver vantage. Alias targets must
/// lie within a configured suffix in this view.
#[derive(Clone, Debug)]
pub struct DnsScope {
    pub name: String,
    pub view: String,
    pub vantage: String,
    pub space: String,
    pub alias_zones: BTreeSet<String>,
    pub max_aliases: u8,
    pub visibility: Visibility,
    /// A time from the estate clock at or before dispatch.
    pub observed: Time,
    pub valid_until: Time,
}

/// An address reader for one DNS-over-HTTPS route and grant. Each query is
/// sent only when the estate registry asks for the bound name and family.
pub struct DnsHttp<'a> {
    call: &'a Call,
    exchange: &'a dyn HttpExchange,
    scope: DnsScope,
    name: Name,
    service_transport: Option<Transport>,
    zones: Vec<Name>,
}

impl fmt::Debug for DnsHttp<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("DnsHttp").finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selector {
    name: String,
    space: String,
}

impl<'a> DnsHttp<'a> {
    /// Pin `/dns-query` to an authenticated resolver and one scoped name.
    /// # Errors
    /// Incomplete scope, an unprotected exchange or invalid DNS names.
    pub fn new(
        call: &'a Call,
        exchange: &'a dyn HttpExchange,
        scope: DnsScope,
    ) -> Result<Self, SourceError> {
        if !exchange.protects_secrets()
            || scope.view.is_empty()
            || scope.vantage.is_empty()
            || scope.space.is_empty()
            || scope.max_aliases > MAX_ALIASES
            || scope.valid_until <= scope.observed
        {
            return Err(SourceError::Denied);
        }
        let (name, service_transport) = selection_name(&scope.name)?;
        let zones = scope
            .alias_zones
            .iter()
            .map(|name| fqdn(name))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            call,
            exchange,
            scope,
            name,
            service_transport,
            zones,
        })
    }

    fn fetch(&self, question: Question) -> Result<(Message, u32), SourceError> {
        let mut message = Message::new(0, MessageType::Query, OpCode::Query);
        message.metadata.recursion_desired = true;
        message.queries.push(question.clone());
        let mut request = HttpRequest::new("POST", "/dns-query")
            .header("Accept", MEDIA)
            .header("Content-Type", MEDIA)
            .header("Cache-Control", "no-cache");
        request.body = message.to_vec().map_err(|_| SourceError::Unsupported)?;
        let reply = read_http(self.call, self.exchange, &request)?;
        if !single_header(&reply, "Content-Type")?
            .is_some_and(|value| value.eq_ignore_ascii_case(MEDIA))
            || reply.body.len() > usize::from(u16::MAX)
        {
            return Err(SourceError::Unsupported);
        }
        let age = single_header(&reply, "Age")?
            .map(|value| {
                if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(SourceError::Unsupported);
                }
                value.parse::<u32>().map_err(|_| SourceError::Unsupported)
            })
            .transpose()?
            .unwrap_or(0);
        let mut decoder = BinDecoder::new(&reply.body);
        let answer = Message::read(&mut decoder).map_err(|_| SourceError::Unsupported)?;
        if !decoder.is_empty() {
            return Err(SourceError::Unsupported);
        }
        if answer.metadata.id != 0
            || answer.metadata.message_type != MessageType::Response
            || answer.metadata.op_code != OpCode::Query
            || answer.metadata.truncation
            || answer.queries != [question]
        {
            return Err(SourceError::Unavailable);
        }
        Ok((answer, age))
    }

    fn resolve(
        &self,
        mut name: Name,
        family: Family,
        max_rows: usize,
        max_aliases: u8,
    ) -> Result<Resolution, SourceError> {
        let kind = match family {
            Family::V4 => RecordType::A,
            Family::V6 => RecordType::AAAA,
        };
        let mut visited = BTreeSet::new();
        let mut ceiling = u32::MAX;
        let mut aliases = Vec::new();
        for depth in 0..=max_aliases {
            if !visited.insert(name.clone()) {
                return Err(SourceError::Unsupported);
            }
            let (response, age) = self.fetch(Question::query(name.clone(), kind))?;
            let status = response.metadata.response_code;
            if !matches!(status, ResponseCode::NoError | ResponseCode::NXDomain) {
                return Err(SourceError::Unavailable);
            }
            let mut addresses = BTreeMap::new();
            let mut targets = BTreeSet::new();
            for record in response.answers.iter().filter(|record| record.name == name) {
                if record.dns_class != DNSClass::IN {
                    return Err(SourceError::Unavailable);
                }
                let remaining = record.ttl.saturating_sub(age);
                match &record.data {
                    RData::CNAME(target) => {
                        if !targets.insert(target.0.to_lowercase()) {
                            return Err(SourceError::Unsupported);
                        }
                        ceiling = ceiling.min(remaining);
                    }
                    data if record.record_type() == kind => {
                        let ip = data.ip_addr().ok_or(SourceError::Unsupported)?;
                        if addresses.insert(ip, remaining).is_some() || addresses.len() > max_rows {
                            return Err(SourceError::Unsupported);
                        }
                    }
                    _ => {}
                }
            }
            if !targets.is_empty() {
                if targets.len() != 1
                    || !addresses.is_empty()
                    || depth == max_aliases
                    || status != ResponseCode::NoError
                {
                    return Err(SourceError::Unsupported);
                }
                let target = targets.pop_first().ok_or(SourceError::Unsupported)?;
                if !self.zones.iter().any(|zone| zone.zone_of(&target)) {
                    return Err(SourceError::Denied);
                }
                aliases.push(target.to_ascii());
                name = target;
                continue;
            }
            let ttl = if addresses.is_empty() {
                negative_ttl(&name, &response, age)?
            } else {
                if status != ResponseCode::NoError {
                    return Err(SourceError::Unavailable);
                }
                *addresses.values().min().ok_or(SourceError::Unsupported)?
            };
            return Ok(Resolution {
                records: addresses.into_keys().collect(),
                final_name: name.to_ascii(),
                aliases,
                status,
                ttl: ceiling.min(ttl),
            });
        }
        Err(SourceError::Unsupported)
    }

    fn address_records(&self, query: &Query, limit: usize) -> Result<AnswerSet, SourceError> {
        let Port::Fixed(port) = query.port else {
            return Err(SourceError::Unsupported);
        };
        let resolved = self.resolve(
            self.name.clone(),
            query.family,
            limit,
            self.scope.max_aliases,
        )?;
        let records = resolved
            .records
            .into_iter()
            .map(|address| AnswerSocket {
                target: resolved.final_name.clone(),
                address,
                port,
                priority: None,
                weight: None,
            })
            .collect();
        Ok(AnswerSet {
            records,
            aliases: resolved.aliases,
            status: resolved.status,
            ttl: resolved.ttl,
        })
    }

    fn service_records(&self, query: &Query, limit: usize) -> Result<AnswerSet, SourceError> {
        let (answer, age) = self.fetch(Question::query(self.name.clone(), RecordType::SRV))?;
        let status = answer.metadata.response_code;
        if !matches!(status, ResponseCode::NoError | ResponseCode::NXDomain) {
            return Err(SourceError::Unavailable);
        }
        let mut targets = BTreeSet::new();
        let mut ttl = u32::MAX;
        for record in answer
            .answers
            .iter()
            .filter(|record| record.name == self.name)
        {
            if record.dns_class != DNSClass::IN || matches!(record.data, RData::CNAME(_)) {
                return Err(SourceError::Unsupported);
            }
            let RData::SRV(service) = &record.data else {
                continue;
            };
            if !targets.insert((
                service.target.to_lowercase(),
                service.port,
                service.priority,
                service.weight,
            )) || targets.len() > limit.min(MAX_SERVICE_TARGETS)
            {
                return Err(SourceError::Unsupported);
            }
            ttl = ttl.min(record.ttl.saturating_sub(age));
        }
        if targets.is_empty() {
            return Ok(AnswerSet {
                records: vec![],
                aliases: vec![],
                status,
                ttl: negative_ttl(&self.name, &answer, age)?,
            });
        }
        if status != ResponseCode::NoError {
            return Err(SourceError::Unavailable);
        }
        if targets.iter().any(|(target, _, _, _)| target.is_root()) {
            if targets.len() != 1 {
                return Err(SourceError::Unsupported);
            }
            return Ok(AnswerSet {
                records: vec![],
                aliases: vec![],
                status,
                ttl,
            });
        }
        for (target, port, _, _) in &targets {
            if *port == 0
                || !matches!(query.port, Port::Reported) && query.port != Port::Fixed(*port)
            {
                return Err(SourceError::Unsupported);
            }
            if !self.zones.iter().any(|zone| zone.zone_of(target)) {
                return Err(SourceError::Denied);
            }
        }
        let mut records = Vec::new();
        let mut resolved = BTreeMap::new();
        for (target, port, priority, weight) in targets {
            let remaining = limit - records.len();
            let child = match resolved.entry(target.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(self.resolve(target.clone(), query.family, remaining, 0)?)
                }
            };
            if child.records.is_empty() || child.records.len() > remaining {
                return Err(SourceError::Unavailable);
            }
            ttl = ttl.min(child.ttl);
            records.extend(child.records.iter().copied().map(|address| AnswerSocket {
                target: target.to_ascii(),
                address,
                port,
                priority: Some(priority),
                weight: Some(weight),
            }));
        }
        Ok(AnswerSet {
            records,
            aliases: vec![],
            status,
            ttl,
        })
    }
}

struct Resolution {
    records: Vec<IpAddr>,
    final_name: String,
    aliases: Vec<String>,
    status: ResponseCode,
    ttl: u32,
}

#[derive(Serialize)]
struct AnswerSocket {
    target: String,
    address: IpAddr,
    port: u16,
    priority: Option<u16>,
    weight: Option<u16>,
}

struct AnswerSet {
    records: Vec<AnswerSocket>,
    aliases: Vec<String>,
    status: ResponseCode,
    ttl: u32,
}

impl Reader for DnsHttp<'_> {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        let binding = question.binding();
        let profile_matches = match (query.profile, self.service_transport) {
            (Profile::Dns, None) => true,
            (Profile::Srv, Some(transport)) => transport == query.transport,
            _ => false,
        };
        if !profile_matches
            || binding.scope != query.scope
            || next.is_some()
            || query.scope.get("view") != Some(&self.scope.view)
            || query.scope.get("vantage") != Some(&self.scope.vantage)
        {
            return Err(SourceError::Denied);
        }
        let selection: Selector =
            serde_json::from_value(query.selector.clone()).map_err(|_| SourceError::Unsupported)?;
        if selection_name(&selection.name)?.0 != self.name || selection.space != self.scope.space {
            return Err(SourceError::Denied);
        }
        let space = query
            .spaces
            .get(&selection.space)
            .ok_or(SourceError::Denied)?;
        let limit = max_rows.min(query.maximum);
        let resolved = if self.service_transport.is_some() {
            self.service_records(query, limit)?
        } else {
            self.address_records(query, limit)?
        };
        if resolved.ttl == 0 {
            return Err(SourceError::Unavailable);
        }
        let status: u16 = resolved.status.into();
        let generation = Digest::of(
            "estate.doh-answer",
            &(identity, status, &resolved.aliases, &resolved.records),
        )
        .map_err(|_| SourceError::Unsupported)?
        .to_string();
        let rows = resolved
            .records
            .into_iter()
            .map(|answer| Row {
                entity: Entity {
                    id: answer.target,
                    incarnation: self.name.to_ascii(),
                    attachment: format!("{}:{}", answer.address, answer.port),
                },
                socket: Socket {
                    space: selection.space.clone(),
                    route_domain: space.route_domain,
                    address: answer.address,
                    port: answer.port,
                    transport: query.transport,
                },
                health: Health::Unknown,
                lifecycle: Lifecycle::Serving,
                site: query.scope.get("site").cloned(),
                zone: None,
                priority: answer.priority,
                weight: answer.weight,
                evidence: generation.clone(),
            })
            .collect();
        let expires = Time(
            self.scope
                .observed
                .0
                .saturating_add(u64::from(resolved.ttl)),
        );
        Ok(Page {
            source: binding.source.clone(),
            pin: binding.pin.clone(),
            scope: binding.scope.clone(),
            query: identity,
            generation,
            visibility: self.scope.visibility,
            valid_until: self.scope.valid_until.min(expires),
            next: None,
            rows,
        })
    }
}

fn selection_name(input: &str) -> Result<(Name, Option<Transport>), SourceError> {
    if !input.starts_with('_') {
        return Ok((fqdn(input)?, None));
    }
    let (service, rest) = input.split_once('.').ok_or(SourceError::Denied)?;
    let (protocol, owner) = rest.split_once('.').ok_or(SourceError::Denied)?;
    if !service.as_bytes().get(1..).is_some_and(|label| {
        !label.is_empty()
            && label
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
    }) {
        return Err(SourceError::Denied);
    }
    fqdn(owner)?;
    let transport = match protocol.to_ascii_lowercase().as_str() {
        "_tcp" => Transport::Tcp,
        "_udp" => Transport::Udp,
        _ => return Err(SourceError::Denied),
    };
    Ok((
        Name::from_ascii(input)
            .map_err(|_| SourceError::Denied)?
            .to_lowercase(),
        Some(transport),
    ))
}

fn fqdn(name: &str) -> Result<Name, SourceError> {
    if !name.ends_with('.')
        || name.len() > 254
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
    {
        return Err(SourceError::Denied);
    }
    let name = Name::from_ascii(name).map_err(|_| SourceError::Denied)?;
    if name.is_root() {
        return Err(SourceError::Denied);
    }
    Ok(name.to_lowercase())
}

fn negative_ttl(name: &Name, response: &Message, age: u32) -> Result<u32, SourceError> {
    let mut authorities = response.authorities.iter().filter_map(|record| {
        let RData::SOA(soa) = &record.data else {
            return None;
        };
        (record.name.zone_of(name) && record.dns_class == DNSClass::IN)
            .then(|| record.ttl.min(soa.minimum).saturating_sub(age))
    });
    let ttl = authorities.next().ok_or(SourceError::Unavailable)?;
    if authorities.next().is_some() {
        return Err(SourceError::Unavailable);
    }
    Ok(ttl)
}

fn single_header<'a>(reply: &'a HttpReply, name: &str) -> Result<Option<&'a str>, SourceError> {
    let mut values = reply
        .headers
        .iter()
        .filter(|(label, _)| label.eq_ignore_ascii_case(name));
    let first = values.next().map(|(_, value)| value.as_str());
    if values.next().is_some() {
        return Err(SourceError::Unsupported);
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use bigip_orchestrator::estate::{
        contracts::{Binding, Disposition, OperationKey, ReadRequest, Registry},
        endpoints::{EndpointSet, Limits, ReadError, Space, Transport, read, register},
        inventory::Coverage,
    };
    use hickory_proto::rr::{
        Record,
        rdata::{A, CNAME, SOA},
    };
    use serde_json::json;

    use super::*;
    use crate::Problem;

    struct Resolver(Mutex<VecDeque<(String, HttpReply)>>);

    impl HttpExchange for Resolver {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            assert_eq!(request.method, "POST");
            assert_eq!(request.path, "/dns-query");
            assert_eq!(request.header_value("Content-Type"), Some(MEDIA));
            assert_eq!(request.header_value("Cache-Control"), Some("no-cache"));
            let dns = Message::from_vec(&request.body).unwrap();
            let (name, reply) = self.0.lock().unwrap().pop_front().unwrap();
            assert_eq!(dns.metadata.id, 0);
            assert!(dns.metadata.recursion_desired);
            let expected = Message::from_vec(&reply.body).unwrap();
            assert_eq!(dns.queries, expected.queries);
            assert_eq!(dns.queries[0].name, selection_name(&name).unwrap().0);
            Ok(reply)
        }

        fn protects_secrets(&self) -> bool {
            true
        }
    }

    fn scope() -> DnsScope {
        DnsScope {
            name: "shop.test.".into(),
            view: "private".into(),
            vantage: "east".into(),
            space: "origins".into(),
            alias_zones: ["test.".into()].into(),
            max_aliases: 3,
            visibility: Visibility::Complete,
            observed: Time(100),
            valid_until: Time(180),
        }
    }

    fn selection() -> Query {
        Query {
            profile: Profile::Dns,
            scope: BTreeMap::from([
                ("view".into(), "private".into()),
                ("vantage".into(), "east".into()),
            ]),
            selector: json!({"name":"shop.test.","space":"origins"}),
            family: Family::V4,
            port: Port::Fixed(8080),
            transport: Transport::Tcp,
            spaces: BTreeMap::from([(
                "origins".into(),
                Space {
                    ranges: vec!["10.42.1.0/24".parse().unwrap()],
                    route_domain: Some(11),
                },
            )]),
            minimum: 1,
            maximum: 10,
            required_ready: 0,
            allow_restricted_addresses: false,
        }
    }

    fn query(routes: &Resolver, selected: &Query) -> Result<EndpointSet, ReadError> {
        query_with_scope(routes, selected, scope())
    }

    fn query_with_scope(
        routes: &Resolver,
        selected: &Query,
        scope: DnsScope,
    ) -> Result<EndpointSet, ReadError> {
        let call = Call::new();
        let mut reader = DnsHttp::new(&call, routes, scope).unwrap();
        let operation = OperationKey {
            contract: "std/endpoints@1".into(),
            operation: selected.profile.operation().into(),
        };
        let binding = Binding {
            pin: "fixture/doh@1".into(),
            source: "east-resolver".into(),
            purpose: "shop".into(),
            scope: selected.scope.clone(),
            operations: [operation.clone()].into(),
        };
        let mut registry = Registry::default();
        register(&mut registry).unwrap();
        let wire = selected.wire().unwrap();
        let question = registry
            .read(
                ReadRequest {
                    operation,
                    disposition: Disposition::Read,
                    purpose: &binding.purpose,
                    scope: &binding.scope,
                    query: &wire,
                },
                &binding,
            )
            .unwrap();
        read(
            &question,
            selected,
            Limits { pages: 1, rows: 10 },
            Time(101),
            &mut reader,
        )
    }

    fn response(
        name: &str,
        status: ResponseCode,
        age: u32,
        records: Vec<Record>,
        authority: Option<Record>,
    ) -> (String, HttpReply) {
        let mut message = Message::response(0, OpCode::Query);
        message.metadata.response_code = status;
        message
            .queries
            .push(Question::query(fqdn(name).unwrap(), RecordType::A));
        message.answers = records;
        message.authorities.extend(authority);
        (
            name.into(),
            HttpReply {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), MEDIA.into()),
                    ("Age".into(), age.to_string()),
                ],
                body: message.to_vec().unwrap(),
            },
        )
    }

    fn alias(name: &str, target: &str, ttl: u32) -> Record {
        Record::from_rdata(
            fqdn(name).unwrap(),
            ttl,
            RData::CNAME(CNAME(fqdn(target).unwrap())),
        )
    }

    #[test]
    fn doh_follows_the_scoped_alias_and_respects_the_shortest_remaining_ttl() {
        let resolver = Resolver(Mutex::new(VecDeque::from([
            response(
                "shop.test.",
                ResponseCode::NoError,
                7,
                vec![alias("shop.test.", "origin.test.", 40)],
                None,
            ),
            response(
                "origin.test.",
                ResponseCode::NoError,
                11,
                vec![Record::from_rdata(
                    fqdn("origin.test.").unwrap(),
                    80,
                    RData::A(A::new(10, 42, 1, 7)),
                )],
                None,
            ),
        ])));
        let result = query(&resolver, &selection()).unwrap();
        assert_eq!(result.valid_until, Time(133));
        assert_eq!(result.coverage, Coverage::Complete);
        let (socket, member) = result.members.first_key_value().unwrap();
        assert_eq!(socket.address.to_string(), "10.42.1.7");
        assert_eq!(socket.port, 8080);
        assert_eq!(socket.route_domain, Some(11));
        assert_eq!(member.health, Health::Unknown);
        assert!(resolver.0.lock().unwrap().is_empty());
    }

    #[test]
    fn doh_refuses_foreign_scope_before_io_and_rejects_an_out_of_zone_alias() {
        let mut selected = selection();
        selected.scope.insert("vantage".into(), "west".into());
        assert!(matches!(
            query(&Resolver(Mutex::default()), &selected),
            Err(ReadError::Source(SourceError::Denied))
        ));
        let resolver = Resolver(Mutex::new(VecDeque::from([response(
            "shop.test.",
            ResponseCode::NoError,
            0,
            vec![alias("shop.test.", "outside.invalid.", 40)],
            None,
        )])));
        assert!(matches!(
            query(&resolver, &selection()),
            Err(ReadError::Source(SourceError::Denied))
        ));
        assert!(resolver.0.lock().unwrap().is_empty());
    }

    #[test]
    fn doh_distinguishes_a_cached_negative_answer_from_an_unavailable_resolver() {
        let zone = fqdn("test.").unwrap();
        let negative = Record::from_rdata(
            zone,
            70,
            RData::SOA(SOA::new(
                fqdn("ns.test.").unwrap(),
                fqdn("hostmaster.test.").unwrap(),
                1,
                300,
                60,
                900,
                30,
            )),
        );
        let resolver = Resolver(Mutex::new(VecDeque::from([
            response(
                "shop.test.",
                ResponseCode::NXDomain,
                4,
                vec![],
                Some(negative),
            ),
            response("shop.test.", ResponseCode::ServFail, 0, vec![], None),
        ])));
        let selected = selection();
        let result = query(&resolver, &selected).unwrap();
        assert_eq!(result.coverage, Coverage::Complete);
        assert_eq!(result.valid_until, Time(126));
        assert!(result.members.is_empty());
        assert!(!result.ready(&selected, Time(101)));
        assert!(matches!(
            query(&resolver, &selected),
            Err(ReadError::Source(SourceError::Unavailable))
        ));
    }

    #[test]
    fn doh_requests_ipv6_and_refuses_to_repeat_an_alias() {
        use hickory_proto::rr::rdata::AAAA;

        let mut selected = selection();
        selected.family = Family::V6;
        selected.spaces.get_mut("origins").unwrap().ranges =
            vec!["2001:db8:42::/48".parse().unwrap()];
        let name = fqdn("shop.test.").unwrap();
        let (key, mut reply) = response(
            "shop.test.",
            ResponseCode::NoError,
            0,
            vec![Record::from_rdata(
                name.clone(),
                42,
                RData::AAAA(AAAA("2001:db8:42::7".parse().unwrap())),
            )],
            None,
        );
        let mut message = Message::from_vec(&reply.body).unwrap();
        message.queries[0] = Question::query(name, RecordType::AAAA);
        reply.body = message.to_vec().unwrap();
        let result = query(
            &Resolver(Mutex::new(VecDeque::from([(key, reply)]))),
            &selected,
        )
        .unwrap();
        assert_eq!(
            result
                .members
                .first_key_value()
                .unwrap()
                .0
                .address
                .to_string(),
            "2001:db8:42::7"
        );

        let looped = Resolver(Mutex::new(VecDeque::from([
            response(
                "shop.test.",
                ResponseCode::NoError,
                0,
                vec![alias("shop.test.", "origin.test.", 40)],
                None,
            ),
            response(
                "origin.test.",
                ResponseCode::NoError,
                0,
                vec![alias("origin.test.", "shop.test.", 40)],
                None,
            ),
        ])));
        assert!(matches!(
            query(&looped, &selection()),
            Err(ReadError::Source(SourceError::Unsupported))
        ));
        assert!(looped.0.lock().unwrap().is_empty());
    }

    #[test]
    fn doh_resolves_qualified_srv_targets_and_keeps_priority_weight_and_expiry() {
        use hickory_proto::rr::rdata::SRV;

        let mut service_scope = scope();
        service_scope.name = "_https._tcp.shop.test.".into();
        let owner = selection_name(&service_scope.name).unwrap().0;
        let mut selected = selection();
        selected.profile = Profile::Srv;
        selected.selector["name"] = json!(service_scope.name);
        selected.port = Port::Reported;
        let (key, mut first) = response(
            "shop.test.",
            ResponseCode::NoError,
            2,
            vec![
                Record::from_rdata(
                    owner.clone(),
                    20,
                    RData::SRV(SRV::new(10, 7, 443, fqdn("blue.test.").unwrap())),
                ),
                Record::from_rdata(
                    owner.clone(),
                    35,
                    RData::SRV(SRV::new(20, 1, 8443, fqdn("green.test.").unwrap())),
                ),
            ],
            None,
        );
        assert_eq!(key, "shop.test.");
        let mut frame = Message::from_vec(&first.body).unwrap();
        frame.queries[0] = Question::query(owner, RecordType::SRV);
        first.body = frame.to_vec().unwrap();
        let resolver = Resolver(Mutex::new(VecDeque::from([
            (service_scope.name.clone(), first.clone()),
            response(
                "blue.test.",
                ResponseCode::NoError,
                3,
                vec![Record::from_rdata(
                    fqdn("blue.test.").unwrap(),
                    60,
                    RData::A(A::new(10, 42, 1, 7)),
                )],
                None,
            ),
            response(
                "green.test.",
                ResponseCode::NoError,
                2,
                vec![Record::from_rdata(
                    fqdn("green.test.").unwrap(),
                    55,
                    RData::A(A::new(10, 42, 1, 8)),
                )],
                None,
            ),
        ])));
        let result = query_with_scope(&resolver, &selected, service_scope.clone()).unwrap();
        assert_eq!(result.valid_until, Time(118));
        assert_eq!(result.members.len(), 2);
        for (socket, member) in result.members {
            let expected = if socket.port == 443 {
                (Some(10), Some(7))
            } else {
                assert_eq!(socket.port, 8443);
                (Some(20), Some(1))
            };
            assert_eq!((member.priority, member.weight), expected);
        }
        selected.port = Port::Fixed(443);
        let resolver = Resolver(Mutex::new(VecDeque::from([(
            service_scope.name.clone(),
            first,
        )])));
        assert!(matches!(
            query_with_scope(&resolver, &selected, service_scope),
            Err(ReadError::Source(SourceError::Unsupported))
        ));
        assert!(resolver.0.lock().unwrap().is_empty());
    }
}

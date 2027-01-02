// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use hickory_proto::{
    op::OpCode,
    rr::{
        Record as WireRecord,
        rdata::{A, CNAME, NS, SOA},
    },
};

use super::*;

fn provider() -> Rfc2136Tcp {
    let identity = |label| Digest::of("estate-dns-fixture", &label).unwrap();
    Rfc2136Tcp::new(
        Rfc2136Scope {
            server: "127.0.0.1:53".parse().unwrap(),
            tsig_name: "estate-key.".into(),
            primary: "ns.fixture.test.".into(),
            key: Key {
                zone: "fixture.test.".into(),
                view: "private".into(),
                name: "shop.fixture.test.".into(),
                kind: Kind::A,
            },
            route: identity("route"),
            owner: identity("owner"),
            delegation: identity("authority"),
            authority: "fixture".into(),
            generation: 1,
            epoch: 1,
            receipt_suffix: "receipts.fixture.test.".into(),
            receipt_ttl: 30,
            valid_until: Time(u64::MAX),
        },
        &SecretValue::from(vec![1; 32]),
    )
    .unwrap()
}

fn authority(provider: &Rfc2136Tcp, serial: u32) -> WireRecord {
    let data = SOA::new(
        provider.primary.clone(),
        absolute("hostmaster.fixture.test.").unwrap(),
        serial,
        60,
        60,
        900,
        60,
    );
    WireRecord::from_rdata(provider.zone.clone(), 120, RData::SOA(data))
}

#[test]
fn positive_primary_answer_can_include_authority_but_must_cover_the_exact_address_records() {
    let provider = provider();
    let revision = provider.soa(&[authority(&provider, 4)]).unwrap();
    let mut reply = Message::response(1, OpCode::Query);
    reply.metadata.authoritative = true;
    reply.authorities.push(WireRecord::from_rdata(
        provider.zone.clone(),
        120,
        RData::NS(NS(provider.primary.clone())),
    ));
    reply.answers.push(WireRecord::from_rdata(
        provider.address.clone(),
        45,
        RData::A(A::new(192, 0, 2, 45)),
    ));
    let read = |reply: &Message| {
        address_records(
            provider.answers(reply, &revision)?,
            &provider.address,
            provider.rr_type,
            provider.scope.owner,
        )
    };
    let (ttl, records) = read(&reply).unwrap();
    assert_eq!(ttl, Some(45));
    assert_eq!(records.len(), 1);
    reply.answers.push(WireRecord::from_rdata(
        provider.address.clone(),
        60,
        RData::A(A::new(192, 0, 2, 60)),
    ));
    assert!(read(&reply).is_err());
    reply.answers = vec![WireRecord::from_rdata(
        provider.address.clone(),
        45,
        RData::CNAME(CNAME(absolute("alias.fixture.test.").unwrap())),
    )];
    assert!(read(&reply).is_err());
}

#[test]
fn empty_primary_answer_requires_an_soa_for_the_observed_zone_revision() {
    let provider = provider();
    let mut reply = Message::response(1, OpCode::Query);
    reply.metadata.response_code = ResponseCode::NXDomain;
    reply.metadata.authoritative = true;
    let revision = provider.soa(&[authority(&provider, 5)]).unwrap();
    assert!(provider.answers(&reply, &revision).is_err());
    reply.authorities.push(authority(&provider, 4));
    assert!(provider.answers(&reply, &revision).is_err());
    reply.authorities[0] = authority(&provider, 5);
    assert_eq!(provider.answers(&reply, &revision).unwrap(), []);
    reply.metadata.authoritative = false;
    assert!(provider.answers(&reply, &revision).is_err());
}

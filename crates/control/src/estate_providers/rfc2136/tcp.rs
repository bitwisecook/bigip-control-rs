// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

use bigip_orchestrator::estate::inventory::Time;
use hickory_proto::{
    op::{Message, MessageType, OpCode, Query},
    rr::{Name, RecordType, TSigner, rdata::tsig::TsigAlgorithm},
    serialize::binary::{BinDecodable, BinDecoder},
};

use crate::{Call, Class, Delivery, Problem, secret::SecretValue};

const EXCHANGE_LIMIT: Duration = Duration::from_secs(5);
const CLOCK_SKEW: u16 = 60;

pub(super) struct SignedTcp {
    server: SocketAddr,
    signer: TSigner,
    id: u16,
}

impl SignedTcp {
    pub(super) fn new(server: SocketAddr, name: Name, key: &SecretValue) -> Result<Self, Problem> {
        if key.reveal().len() < 16 {
            return Err(authentication());
        }
        let signer = TSigner::new(
            key.reveal().to_vec(),
            TsigAlgorithm::HmacSha256,
            name,
            CLOCK_SKEW,
        )
        .map_err(|_| authentication())?;
        Ok(Self {
            server,
            signer,
            id: Message::query().id,
        })
    }

    pub(super) fn next_id(&mut self) -> u16 {
        self.id = self.id.wrapping_add(1);
        self.id
    }

    pub(super) fn query(
        &mut self,
        call: &Call,
        name: Name,
        kind: RecordType,
    ) -> Result<Message, Problem> {
        let mut query = Message::new(self.next_id(), MessageType::Query, OpCode::Query);
        query.queries.push(Query::query(name, kind));
        self.exchange(call, query)
    }

    pub(super) fn update(&self, call: &Call, encoded: &[u8]) -> Result<Message, Problem> {
        let update = decode(encoded)
            .filter(|msg| msg.op_code == OpCode::Update)
            .ok_or_else(authentication)?;
        self.exchange(call, update)
    }

    fn exchange(&self, call: &Call, mut request: Message) -> Result<Message, Problem> {
        let call = &call.capped_within(EXCHANGE_LIMIT);
        call.check()?;
        let sent = clock()?.0;
        let mut verifier = request
            .finalize(&self.signer, sent)
            .map_err(|_| authentication())?
            .ok_or_else(authentication)?;
        let bytes = request.to_vec().map_err(|_| authentication())?;
        if decode(&bytes).is_none_or(|wire| wire.truncation || wire.signature.is_none()) {
            return Err(authentication());
        }
        let wire = exchange_tcp(call, self.server, &bytes)?;
        let unverified = decode(&wire).ok_or_else(unproved_response)?;
        let signature = unverified
            .signature
            .as_ref()
            .ok_or_else(unproved_response)?;
        if signature.data.time.abs_diff(sent) > u64::from(CLOCK_SKEW)
            || signature.data.time < u64::from(signature.data.fudge)
            || signature.data.oid != request.id
            || signature.data.error.is_some()
            || !signature.data.other.is_empty()
        {
            return Err(unproved_response());
        }
        let response = verifier
            .verify(&wire)
            .map_err(|_| unproved_response())?
            .into_message();
        if response.id != request.id
            || response.op_code != request.op_code
            || response.message_type != MessageType::Response
            || response.truncation
            || response.queries != request.queries
                && !(request.op_code == OpCode::Update && response.queries.is_empty())
        {
            return Err(unproved_response());
        }
        Ok(response)
    }
}

fn decode(bytes: &[u8]) -> Option<Message> {
    let mut decoder = BinDecoder::new(bytes);
    let message = Message::read(&mut decoder).ok()?;
    decoder.is_empty().then_some(message)
}

fn exchange_tcp(call: &Call, address: SocketAddr, bytes: &[u8]) -> Result<Vec<u8>, Problem> {
    let length = u16::try_from(bytes.len()).map_err(|_| authentication())?;
    let mut stream =
        TcpStream::connect_timeout(&address, remaining(call)?).map_err(|_| connection())?;
    let frame = [length.to_be_bytes().as_slice(), bytes].concat();
    let mut sent = 0;
    while sent < frame.len() {
        let delivery = if sent == 0 {
            Delivery::NotSent
        } else {
            Delivery::MaybeDelivered
        };
        stream
            .set_write_timeout(Some(
                remaining(call).map_err(|error| error.delivered(delivery))?,
            ))
            .map_err(|_| connection().delivered(delivery))?;
        let wrote = stream.write(&frame[sent..]).map_err(|_| interrupted())?;
        if wrote == 0 {
            return Err(interrupted());
        }
        sent += wrote;
    }
    let mut header = [0; 2];
    read_frame(call, &mut stream, &mut header)?;
    let mut response = vec![0; usize::from(u16::from_be_bytes(header))];
    read_frame(call, &mut stream, &mut response)?;
    Ok(response)
}

fn read_frame(call: &Call, stream: &mut TcpStream, mut buffer: &mut [u8]) -> Result<(), Problem> {
    while !buffer.is_empty() {
        let timeout = remaining(call).map_err(|error| error.delivered(Delivery::MaybeDelivered))?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|_| interrupted())?;
        let read = stream.read(buffer).map_err(|_| interrupted())?;
        if read == 0 {
            return Err(interrupted());
        }
        buffer = &mut buffer[read..];
    }
    Ok(())
}

fn remaining(call: &Call) -> Result<Duration, Problem> {
    call.check()?;
    let time = call.remaining().unwrap_or(EXCHANGE_LIMIT);
    if time.is_zero() {
        return Err(Problem::new(
            Class::Deadline,
            "bigip.call.deadline",
            "the DNS exchange deadline passed",
        ));
    }
    Ok(time)
}

pub(super) fn clock() -> Result<Time, Problem> {
    let now = crate::clock::since_epoch().as_secs();
    if now == 0 {
        return Err(authentication());
    }
    Ok(Time(now))
}

fn authentication() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.requirements",
        "the DNS request or TSIG credential is invalid",
    )
}

fn unproved_response() -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.preview.requirements",
        "the DNS response could not be authenticated and correlated",
    )
    .delivered(Delivery::MaybeDelivered)
}

fn connection() -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.transport.refused",
        "the authenticated DNS authority could not be reached",
    )
}

fn interrupted() -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.transport.lost-reply",
        "the authenticated DNS exchange did not complete",
    )
    .delivered(Delivery::MaybeDelivered)
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One exclusive address record and its operation receipt on a pinned primary.

mod tcp;

#[cfg(test)]
mod tests;

use std::{collections::BTreeMap, fmt, net::SocketAddr, time::Duration};

use bigip_orchestrator::estate::{
    definitions::Digest,
    inventory::Time,
    publication::{
        Key, Kind, PublicationError, Readback, Record,
        executor::{Current, Operation, Provider, Receipt, Status},
        rfc2136::{Witness, ZoneRevision, update_witnessed_at_zone},
    },
};
use hickory_proto::{
    op::{Message, ResponseCode},
    rr::{DNSClass, Name, RData, RecordType},
};
use serde::de::IntoDeserializer;

use crate::{Call, Class, Delivery, Error, Problem, secret::SecretValue};

use tcp::SignedTcp;

const OPERATION_LIMIT: Duration = Duration::from_secs(30);

/// The authenticated provisioning grant for one exclusively owned A or AAAA
/// record and its receipt namespace. The primary must advance its SOA serial
/// on each dynamic change, including a change to the record set's TTL.
#[derive(Clone, Debug)]
pub struct Rfc2136Scope {
    pub server: SocketAddr,
    pub tsig_name: String,
    pub primary: String,
    pub key: Key,
    pub route: Digest,
    pub owner: Digest,
    pub delegation: Digest,
    pub authority: String,
    pub generation: u64,
    pub epoch: u64,
    pub receipt_suffix: String,
    pub receipt_ttl: u32,
    pub valid_until: Time,
}

/// A signed TCP RFC 2136 backend for
/// [`DnsExecutor`](bigip_orchestrator::estate::publication::executor::DnsExecutor).
/// Each mutation uses the exact address, receipt and SOA prerequisites. A
/// reopened worker independently reads the original receipt and address.
pub struct Rfc2136Tcp {
    scope: Rfc2136Scope,
    zone: Name,
    address: Name,
    primary: Name,
    rr_type: RecordType,
    tcp: SignedTcp,
}

impl fmt::Debug for Rfc2136Tcp {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Rfc2136Tcp")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl Rfc2136Tcp {
    /// Bind one zone and view to its dedicated TSIG credential, socket and
    /// authoritative primary. Provision the credential's rights over the
    /// address and the receipt namespace independently and use a private path
    /// if DNS record confidentiality is required.
    ///
    /// # Errors
    /// The scope is incomplete, expired, or outside the supported address and
    /// receipt grant, or the authentication input is invalid.
    pub fn new(scope: Rfc2136Scope, key: &SecretValue) -> Result<Self, Problem> {
        let zone = absolute(&scope.key.zone)?;
        let address = absolute(&scope.key.name)?;
        let primary = absolute(&scope.primary)?;
        let receipt = absolute(&scope.receipt_suffix)?;
        let rr_type = match scope.key.kind {
            Kind::A => RecordType::A,
            Kind::Aaaa => RecordType::AAAA,
            Kind::Txt => return Err(scope_problem()),
        };
        if !zone.zone_of(&address)
            || !zone.zone_of(&receipt)
            || receipt == zone
            || receipt.zone_of(&address)
            || scope.receipt_suffix.len() > 188
            || scope.key.view.trim().is_empty()
            || scope.authority.trim().is_empty()
            || scope.epoch == 0
            || scope.generation == 0
            || scope.receipt_ttl == 0
            || scope.server.port() == 0
            || scope.server.ip().is_unspecified()
            || scope.server.ip().is_multicast()
            || scope.valid_until <= tcp::clock()?
        {
            return Err(scope_problem());
        }
        let tcp = SignedTcp::new(scope.server, absolute(&scope.tsig_name)?, key)?;
        Ok(Self {
            scope,
            zone,
            address,
            primary,
            rr_type,
            tcp,
        })
    }

    fn observe(&mut self, call: &Call, witness: Option<&Witness>) -> Result<Observation, Problem> {
        let now = tcp::clock()?;
        if now >= self.scope.valid_until {
            return Err(scope_problem());
        }
        let revision = self.revision(call)?;
        let records = self.rrset(call, self.address.clone(), self.rr_type, &revision)?;
        let (ttl, values) =
            address_records(&records, &self.address, self.rr_type, self.scope.owner)?;
        let marker = witness
            .map(|witness| self.marker(call, witness, &revision))
            .transpose()?
            .flatten();
        if self.revision(call)? != revision || tcp::clock()? >= self.scope.valid_until {
            return Err(stale_problem());
        }
        let read = Readback {
            key: self.scope.key.clone(),
            route: self.scope.route,
            scope_epoch: self.scope.epoch,
            delegation: self.scope.delegation,
            revision: revision.serial.to_string(),
            complete: true,
            authoritative: true,
            valid_until: self
                .scope
                .valid_until
                .min(Time(now.0.saturating_add(OPERATION_LIMIT.as_secs()))),
            ttl,
            values,
        };
        Ok(Observation {
            read,
            revision,
            marker,
        })
    }

    fn revision(&mut self, call: &Call) -> Result<ZoneRevision, Problem> {
        let reply = self.tcp.query(call, self.zone.clone(), RecordType::SOA)?;
        if reply.response_code != ResponseCode::NoError || !reply.authoritative {
            return Err(unauthoritative());
        }
        self.soa(&reply.answers)
    }

    fn soa(&self, records: &[hickory_proto::rr::Record]) -> Result<ZoneRevision, Problem> {
        let [record] = records else {
            return Err(unauthoritative());
        };
        let RData::SOA(soa) = &record.data else {
            return Err(unauthoritative());
        };
        if record.name != self.zone || record.dns_class != DNSClass::IN || soa.mname != self.primary
        {
            return Err(unauthoritative());
        }
        Ok(ZoneRevision {
            primary: soa.mname.to_lowercase().to_ascii(),
            mailbox: soa.rname.to_lowercase().to_ascii(),
            serial: soa.serial,
            refresh: soa.refresh,
            retry: soa.retry,
            expire: soa.expire,
            minimum: soa.minimum,
        })
    }

    fn answers<'a>(
        &self,
        response: &'a Message,
        revision: &ZoneRevision,
    ) -> Result<&'a [hickory_proto::rr::Record], Problem> {
        if response.authoritative
            && matches!(
                response.response_code,
                ResponseCode::NoError | ResponseCode::NXDomain
            )
            && if response.answers.is_empty() {
                &self.soa(&response.authorities)? == revision
            } else {
                response.response_code == ResponseCode::NoError
            }
        {
            Ok(&response.answers)
        } else {
            Err(unauthoritative())
        }
    }

    fn rrset(
        &mut self,
        call: &Call,
        name: Name,
        kind: RecordType,
        revision: &ZoneRevision,
    ) -> Result<Vec<hickory_proto::rr::Record>, Problem> {
        let response = self.tcp.query(call, name.clone(), kind)?;
        if !self.answers(&response, revision)?.is_empty() {
            self.check_wildcards(call, name, kind, revision)?;
        }
        Ok(response.answers)
    }

    fn check_wildcards(
        &mut self,
        call: &Call,
        mut name: Name,
        kind: RecordType,
        revision: &ZoneRevision,
    ) -> Result<(), Problem> {
        // An authoritative answer can have the requested owner name even
        // when it was synthesized. Qualify explicit address and receipt
        // records only where no applicable wildcard answer is exposed.
        while name != self.zone {
            name = name.base_name();
            let wildcard =
                Name::from_ascii(format!("*.{}", name.to_ascii())).map_err(|_| scope_problem())?;
            let reply = self.tcp.query(call, wildcard, kind)?;
            if !self.answers(&reply, revision)?.is_empty() {
                return Err(unauthoritative());
            }
        }
        Ok(())
    }

    fn marker(
        &mut self,
        call: &Call,
        witness: &Witness,
        revision: &ZoneRevision,
    ) -> Result<Option<Digest>, Problem> {
        let name = absolute(witness.name())?;
        let records = self.rrset(call, name.clone(), RecordType::TXT, revision)?;
        match records.as_slice() {
            [] => Ok(None),
            [record] if record.name == name && record.dns_class == DNSClass::IN => {
                let RData::TXT(txt) = &record.data else {
                    return Err(unauthoritative());
                };
                let [value] = txt.txt_data.as_ref() else {
                    return Err(unauthoritative());
                };
                let value = std::str::from_utf8(value).map_err(|_| unauthoritative())?;
                serde::Deserialize::deserialize(value.into_deserializer())
                    .map(Some)
                    .map_err(|_: serde::de::value::Error| unauthoritative())
            }
            _ => Err(unauthoritative()),
        }
    }

    fn witness(
        &self,
        operation: &Operation<'_>,
        prior: Option<Digest>,
    ) -> Result<Witness, Problem> {
        let change = operation.change;
        if change.key != self.scope.key
            || change.route != self.scope.route
            || change.owner != self.scope.owner
            || change.delegation != self.scope.delegation
            || change.scope_epoch != self.scope.epoch
            || operation.attempt.target_generation != self.scope.generation
            || operation.attempt.writer_epoch != self.scope.epoch
            || operation.pending_task.is_some()
            || change.identity().map_err(|_| scope_problem())? != operation.material
        {
            return Err(scope_problem());
        }
        Witness::new(
            change,
            operation.attempt.id,
            &self.scope.receipt_suffix,
            prior,
            self.scope.receipt_ttl,
        )
        .map_err(|_| scope_problem())
    }
}

struct Observation {
    read: Readback,
    revision: ZoneRevision,
    marker: Option<Digest>,
}

impl Provider for Rfc2136Tcp {
    fn current(&mut self, call: &Call, key: &Key) -> Result<Current, Error> {
        if *key != self.scope.key {
            return Err(scope_problem().into());
        }
        let observation = self.observe(&call.capped_within(OPERATION_LIMIT), None)?;
        Ok(Current {
            authority: self.scope.authority.clone(),
            generation: self.scope.generation,
            epoch: self.scope.epoch,
            now: tcp::clock()?,
            facts: [self.scope.delegation].into(),
            records: observation.read,
        })
    }

    fn apply(&mut self, call: &Call, operation: &Operation<'_>) -> Result<Receipt, Error> {
        let call = &call.capped_within(OPERATION_LIMIT);
        let witness = self.witness(operation, None)?;
        let observation = self
            .observe(call, Some(&witness))
            .map_err(|error| error.delivered(Delivery::NotSent))?;
        let witness = self.witness(operation, observation.marker)?;
        let message = update_witnessed_at_zone(
            self.tcp.next_id(),
            operation.change,
            &observation.read,
            tcp::clock()?,
            &witness,
            &observation.revision,
            |_| Err(PublicationError::Scope),
        )
        .map_err(|_| stale_problem())?;
        let reply = self.tcp.update(call, &message)?;
        match reply.response_code {
            ResponseCode::NoError => self.inspect(call, operation).map_err(|error| {
                error
                    .problem()
                    .clone()
                    .delivered(Delivery::MaybeDelivered)
                    .into()
            }),
            code @ (ResponseCode::NXDomain
            | ResponseCode::YXDomain
            | ResponseCode::NXRRSet
            | ResponseCode::YXRRSet
            | ResponseCode::Refused
            | ResponseCode::NotAuth
            | ResponseCode::NotZone
            | ResponseCode::FormErr
            | ResponseCode::NotImp) => Ok(receipt(
                operation,
                Status::Refused,
                (u16::from(code), observation.revision.serial),
            )?),
            code => Ok(receipt(
                operation,
                Status::Unknown,
                (u16::from(code), observation.revision.serial),
            )?),
        }
    }

    fn inspect(&mut self, call: &Call, operation: &Operation<'_>) -> Result<Receipt, Error> {
        let witness = self.witness(operation, None)?;
        let observation = self.observe(&call.capped_within(OPERATION_LIMIT), Some(&witness))?;
        let now = tcp::clock()?;
        let proof = operation.change.verify(&observation.read, now).ok();
        if let Some(proof) = proof.filter(|_| observation.marker == Some(witness.expected())) {
            let actual = Box::new(observation.read);
            return Ok(receipt(
                operation,
                Status::Applied { actual, now },
                (witness.expected(), proof),
            )?);
        }
        Ok(receipt(
            operation,
            Status::Unknown,
            (observation.revision.serial, observation.marker),
        )?)
    }
}

fn address_records(
    records: &[hickory_proto::rr::Record],
    name: &Name,
    kind: RecordType,
    owner: Digest,
) -> Result<(Option<u32>, BTreeMap<Record, Digest>), Problem> {
    let mut ttl = None;
    let mut values = BTreeMap::new();
    for record in records {
        let value = match (&record.data, kind) {
            (RData::A(address), RecordType::A) => Record::A(address.0),
            (RData::AAAA(address), RecordType::AAAA) => Record::Aaaa(address.0),
            _ => return Err(unauthoritative()),
        };
        if record.name != *name
            || record.dns_class != DNSClass::IN
            || record.ttl == 0
            || ttl.is_some_and(|prior| prior != record.ttl)
            || values.insert(value, owner).is_some()
        {
            return Err(unauthoritative());
        }
        ttl = Some(record.ttl);
    }
    Ok((ttl, values))
}

fn receipt(
    operation: &Operation<'_>,
    status: Status,
    evidence: impl serde::Serialize,
) -> Result<Receipt, Problem> {
    let attempt = operation.attempt.id;
    let route = operation.change.route;
    let material = operation.material;
    let proof = Digest::of(
        "estate.dns-rfc2136-observation",
        &(attempt, route, material, evidence),
    )
    .map_err(|_| scope_problem())?;
    Ok(Receipt {
        attempt,
        route,
        material,
        proof,
        task: None,
        status,
    })
}

fn absolute(text: &str) -> Result<Name, Problem> {
    if text.len() > 254
        || !text.strip_suffix('.').is_some_and(|labels| {
            labels.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && label.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || matches!(byte, b'-' | b'_')
                    })
            })
        })
    {
        return Err(scope_problem());
    }
    Name::from_ascii(text).map_err(|_| scope_problem())
}

fn scope_problem() -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.preview.requirements",
        "the DNS update is outside the qualified primary, route or receipt grant",
    )
}

fn unauthoritative() -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.preview.requirements",
        "the DNS primary did not provide a complete authoritative RRset",
    )
}

fn stale_problem() -> Problem {
    Problem::new(
        Class::Stale,
        "bigip.preview.changed",
        "the authoritative DNS revision or before-image changed",
    )
}

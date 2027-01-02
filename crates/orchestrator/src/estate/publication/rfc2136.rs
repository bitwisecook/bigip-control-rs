// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Conditional RFC 2136 messages for a qualified DNS backend.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{definitions::Digest, inventory::Time};

use super::{Change, Delta, Kind, PublicationError, Readback, Record};

const IN: u16 = 1;
const NONE: u16 = 254;
const ANY: u16 = 255;

/// The provider's separately granted receipt name for this DNS key.
/// Its single TXT value changes in the same server transaction as the `RRset`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Witness {
    name: String,
    change: Digest,
    prior: Option<Digest>,
    expected: Digest,
    ttl: u32,
}

impl Witness {
    /// Bind one attempt to a receipt name within its zone and view. The
    /// caller establishes an exclusive grant on this name independently of
    /// the record grant, and retains the exact `prior` value across restarts.
    /// # Errors
    /// Invalid material, a receipt scope outside the zone, or an invalid TTL.
    pub fn new(
        change: &Change,
        attempt: Digest,
        receipt_scope: &str,
        prior: Option<Digest>,
        ttl: u32,
    ) -> Result<Self, PublicationError> {
        if !super::valid_key(&change.key)
            || !super::absolute(receipt_scope)
            || !receipt_scope
                .strip_suffix(&change.key.zone)
                .is_some_and(|parent| parent.ends_with('.'))
            || ttl == 0
        {
            return Err(PublicationError::Scope);
        }
        let slot = Digest::of("estate.dns-witness-slot", &(change.route, &change.key))
            .map_err(|_| PublicationError::Encoding)?
            .to_string();
        let (left, right) = slot.split_at(32);
        let name = format!("{left}.{right}.{receipt_scope}");
        if !super::absolute(&name) || name == change.key.name {
            return Err(PublicationError::Scope);
        }
        let change = change.identity()?;
        let expected = Digest::of("estate.dns-witness-value", &(change, attempt))
            .map_err(|_| PublicationError::Encoding)?;
        if prior == Some(expected) {
            return Err(PublicationError::Conflict);
        }
        Ok(Self {
            name,
            change,
            prior,
            expected,
            ttl,
        })
    }

    /// The absolute name to inspect on the independently verified authority.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The single expected TXT string. The provider still verifies the exact
    /// authoritative `RRset` and scope when it reconciles the original attempt.
    #[must_use]
    pub fn expected(&self) -> Digest {
        self.expected
    }
}

/// The exact authoritative SOA data that identifies the zone revision.
/// A value-dependent SOA prerequisite also fences changes to record TTLs
/// when the selected server advances its serial for each dynamic update.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZoneRevision {
    pub primary: String,
    pub mailbox: String,
    pub serial: u32,
    pub refresh: i32,
    pub retry: i32,
    pub expire: i32,
    pub minimum: u32,
}

/// Encode one witnessed update conditioned on both the exact selected records
/// and the complete authoritative SOA record observed for this zone.
/// # Errors
/// The selected zone revision changed or an update prerequisite is invalid.
pub fn update_witnessed_at_zone(
    id: u16,
    change: &Change,
    actual: &Readback,
    now: Time,
    witness: &Witness,
    revision: &ZoneRevision,
    txt: impl FnMut(Digest) -> Result<Vec<Vec<u8>>, PublicationError>,
) -> Result<Vec<u8>, PublicationError> {
    if change.identity()? != witness.change || actual.revision != revision.serial.to_string() {
        return Err(PublicationError::Scope);
    }
    update_message(id, change, actual, now, Some(witness), Some(revision), txt)
}

/// Encode the reviewed `RRset` change and its operation receipt in one DNS
/// update. The message must be sent through the independently authorised
/// backend for both names. The receipt precondition protects the observed
/// slot while its expected value attributes the original attempt.
/// # Errors
/// Invalid receipt scope, changed material, or the errors from [`update`].
pub fn update_witnessed(
    id: u16,
    change: &Change,
    actual: &Readback,
    now: Time,
    witness: &Witness,
    txt: impl FnMut(Digest) -> Result<Vec<Vec<u8>>, PublicationError>,
) -> Result<Vec<u8>, PublicationError> {
    if change.identity()? != witness.change {
        return Err(PublicationError::Scope);
    }
    update_message(id, change, actual, now, Some(witness), None, txt)
}

/// Encode one update exactly against the precondition of the read. The caller
/// must send the returned message through its authorised, authenticated DNS
/// backend. TXT octets are resolved by the bound worker, never put in state.
/// The backend still needs to enforce zone, view, owner and operation identity
/// and correlate authoritative inspection after an uncertain submission.
///
/// # Errors
/// Stale authoritative read, unresolved TXT handle, oversized payload, or
/// invalid request. A prerequisite-only message is never a successful update.
pub fn update(
    id: u16,
    change: &Change,
    actual: &Readback,
    now: Time,
    txt: impl FnMut(Digest) -> Result<Vec<Vec<u8>>, PublicationError>,
) -> Result<Vec<u8>, PublicationError> {
    update_message(id, change, actual, now, None, None, txt)
}

fn update_message(
    id: u16,
    change: &Change,
    actual: &Readback,
    now: Time,
    witness: Option<&Witness>,
    revision: Option<&ZoneRevision>,
    mut txt: impl FnMut(Digest) -> Result<Vec<Vec<u8>>, PublicationError>,
) -> Result<Vec<u8>, PublicationError> {
    change.precondition(actual, now)?;
    let kind = record_type(change.key.kind);
    let mut prereq = Section::default();
    let mut updates = Section::default();
    let mut before = BTreeMap::new();
    let mut distinct = BTreeSet::new();
    if actual.values.is_empty() {
        prereq.rr(&change.key.name, kind, NONE, 0, &[])?;
    } else {
        for record in actual.values.keys() {
            let data = rdata(record, &mut txt)?;
            if !distinct.insert(data.clone()) {
                return Err(PublicationError::Conflict);
            }
            prereq.rr(&change.key.name, kind, IN, 0, &data)?;
            before.insert(record, data);
        }
    }
    match &change.delta {
        Delta::Replace { values, ttl } => {
            if !matches!(change.key.kind, Kind::A | Kind::Aaaa)
                || values.is_empty()
                || *ttl == 0
                || values
                    .iter()
                    .any(|record| super::record_kind(record) != change.key.kind)
                || actual.values.values().any(|owner| *owner != change.owner)
            {
                return Err(PublicationError::Scope);
            }
            if !actual.values.is_empty() {
                updates.rr(&change.key.name, kind, ANY, 0, &[])?;
            }
            for record in values {
                updates.rr(&change.key.name, kind, IN, *ttl, &rdata(record, &mut txt)?)?;
            }
        }
        Delta::AddChallenge { value, ttl } => {
            if change.key.kind != Kind::Txt
                || *ttl == 0
                || !change.key.name.starts_with("_acme-challenge.")
                || actual.ttl.is_some_and(|prior| prior != *ttl)
            {
                return Err(PublicationError::Scope);
            }
            let data = rdata(&Record::Txt(*value), &mut txt)?;
            if distinct.contains(&data) {
                return Err(PublicationError::Conflict);
            }
            updates.rr(&change.key.name, kind, IN, *ttl, &data)?;
        }
        Delta::RemoveChallenge { value } => {
            if change.key.kind != Kind::Txt
                || !change.key.name.starts_with("_acme-challenge.")
                || actual.values.get(&Record::Txt(*value)) != Some(&change.owner)
            {
                return Err(PublicationError::Scope);
            }
            let data = before
                .get(&Record::Txt(*value))
                .ok_or(PublicationError::Conflict)?;
            updates.rr(&change.key.name, kind, NONE, 0, data)?;
        }
    }
    if let Some(witness) = witness {
        witness_records(witness, &mut prereq, &mut updates)?;
    }
    if let Some(revision) = revision {
        prereq.rr(&change.key.zone, 6, IN, 0, &zone_revision_data(revision)?)?;
    }
    let mut out = Vec::new();
    for number in [id, 5 << 11, 1, prereq.count, updates.count, 0] {
        out.extend(number.to_be_bytes());
    }
    encode_name(&mut out, &change.key.zone)?;
    out.extend(6u16.to_be_bytes()); // Zone section QTYPE SOA.
    out.extend(IN.to_be_bytes());
    out.extend(prereq.bytes);
    out.extend(updates.bytes);
    if out.len() > usize::from(u16::MAX) {
        return Err(PublicationError::Encoding);
    }
    Ok(out)
}

fn zone_revision_data(revision: &ZoneRevision) -> Result<Vec<u8>, PublicationError> {
    let mut data = Vec::new();
    encode_name(&mut data, &revision.primary)?;
    encode_name(&mut data, &revision.mailbox)?;
    data.extend(revision.serial.to_be_bytes());
    data.extend(revision.refresh.to_be_bytes());
    data.extend(revision.retry.to_be_bytes());
    data.extend(revision.expire.to_be_bytes());
    data.extend(revision.minimum.to_be_bytes());
    Ok(data)
}

fn witness_records(
    witness: &Witness,
    prereq: &mut Section,
    updates: &mut Section,
) -> Result<(), PublicationError> {
    let txt = record_type(Kind::Txt);
    if let Some(prior) = witness.prior {
        let before = witness_txt(prior);
        prereq.rr(&witness.name, txt, IN, 0, &before)?;
        updates.rr(&witness.name, txt, NONE, 0, &before)?;
    } else {
        prereq.rr(&witness.name, txt, NONE, 0, &[])?;
    }
    updates.rr(
        &witness.name,
        txt,
        IN,
        witness.ttl,
        &witness_txt(witness.expected),
    )
}

fn witness_txt(value: Digest) -> Vec<u8> {
    let mut data = vec![64];
    data.extend(value.to_string().bytes());
    data
}

#[derive(Default)]
struct Section {
    count: u16,
    bytes: Vec<u8>,
}

impl Section {
    fn rr(
        &mut self,
        name: &str,
        kind: u16,
        class: u16,
        ttl: u32,
        data: &[u8],
    ) -> Result<(), PublicationError> {
        self.count = self
            .count
            .checked_add(1)
            .ok_or(PublicationError::Encoding)?;
        encode_name(&mut self.bytes, name)?;
        self.bytes.extend(kind.to_be_bytes());
        self.bytes.extend(class.to_be_bytes());
        self.bytes.extend(ttl.to_be_bytes());
        let length = u16::try_from(data.len()).map_err(|_| PublicationError::Encoding)?;
        self.bytes.extend(length.to_be_bytes());
        self.bytes.extend_from_slice(data);
        if self.bytes.len() > usize::from(u16::MAX) {
            return Err(PublicationError::Encoding);
        }
        Ok(())
    }
}

fn encode_name(bytes: &mut Vec<u8>, name: &str) -> Result<(), PublicationError> {
    if !super::absolute(name) {
        return Err(PublicationError::Encoding);
    }
    let stem = name.strip_suffix('.').ok_or(PublicationError::Encoding)?;
    for part in stem.split('.') {
        bytes.push(u8::try_from(part.len()).map_err(|_| PublicationError::Encoding)?);
        bytes.extend_from_slice(part.as_bytes());
    }
    bytes.push(0);
    Ok(())
}

const fn record_type(kind: Kind) -> u16 {
    match kind {
        Kind::A => 1,
        Kind::Aaaa => 28,
        Kind::Txt => 16,
    }
}

fn rdata(
    record: &Record,
    txt: &mut impl FnMut(Digest) -> Result<Vec<Vec<u8>>, PublicationError>,
) -> Result<Vec<u8>, PublicationError> {
    match record {
        Record::A(address) => Ok(address.octets().into()),
        Record::Aaaa(address) => Ok(address.octets().into()),
        Record::Txt(handle) => {
            let strings = txt(*handle)?;
            if strings.is_empty() {
                return Err(PublicationError::Encoding);
            }
            let mut data = Vec::new();
            for string in strings {
                data.push(u8::try_from(string.len()).map_err(|_| PublicationError::Encoding)?);
                data.extend(string);
                if data.len() > usize::from(u16::MAX) {
                    return Err(PublicationError::Encoding);
                }
            }
            Ok(data)
        }
    }
}

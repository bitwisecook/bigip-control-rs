// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Conditional RFC 2136 messages for a qualified DNS backend.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{definitions::Digest, inventory::Time};

use super::{Change, Delta, Kind, PublicationError, Readback, Record};

const IN: u16 = 1;
const NONE: u16 = 254;
const ANY: u16 = 255;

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
    change.precondition(actual, now)?;
    let mut txt = txt;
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

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reviewed DNS changes and exact authoritative completion evidence.

pub mod executor;
pub mod rfc2136;

use std::{
    collections::{BTreeMap, BTreeSet},
    net::{Ipv4Addr, Ipv6Addr},
};

use bigip_estate::{definitions::Digest, inventory::Time};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Kind {
    A,
    Aaaa,
    Txt,
}

/// The exact authorised `RRset`. Private and public provider views are distinct
/// even when the owner name and zone are identical.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Key {
    pub zone: String,
    pub view: String,
    pub name: String,
    pub kind: Kind,
}

/// The provider retains the actual value of a sensitive challenge. The SDK
/// carries only its stable bound handle and owner.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Record {
    A(Ipv4Addr),
    Aaaa(Ipv6Addr),
    Txt(Digest),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Grant {
    pub principal: String,
    pub route: Digest,
    pub owner: Digest,
    pub keys: BTreeSet<Key>,
    pub allow_rrset: bool,
    pub allow_challenge: bool,
    pub until: Time,
}

/// An authoritative read, including the independent zone/delegation proof and
/// exact version a conditional backend must use. Empty is meaningful only on
/// a complete read of the relevant `RRset` and owner attribution.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Readback {
    pub key: Key,
    pub route: Digest,
    pub scope_epoch: u64,
    pub delegation: Digest,
    pub revision: String,
    pub complete: bool,
    pub authoritative: bool,
    pub valid_until: Time,
    pub ttl: Option<u32>,
    pub values: BTreeMap<Record, Digest>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Delta {
    Replace { values: BTreeSet<Record>, ttl: u32 },
    AddChallenge { value: Digest, ttl: u32 },
    RemoveChallenge { value: Digest },
}

/// One exact conditional update for the named writer binding. The durable
/// runner consumes its permit before invoking a backend implementing this CAS.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Change {
    pub key: Key,
    pub route: Digest,
    pub owner: Digest,
    pub scope_epoch: u64,
    pub delegation: Digest,
    pub revision: String,
    pub baseline: Digest,
    pub delta: Delta,
    /// Existing concurrent challenges that this change must leave present.
    pub preserve: Vec<(Record, Digest)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Proposal {
    Satisfied(Digest),
    Change(Box<Change>),
}

#[derive(Debug, Error)]
pub enum PublicationError {
    #[error("the principal or route cannot change this DNS scope")]
    Scope,
    #[error("the full authoritative RRset or delegation proof is unavailable")]
    Unknown,
    #[error("the RRset includes a conflicting owner or invalid record")]
    Conflict,
    #[error("the expected DNS effect has not been verified")]
    Unproved,
    #[error("the DNS material has no canonical representation")]
    Encoding,
}

/// Qualify a whole owned A/AAAA replacement or a single owned TXT change.
/// Updating a challenge leaves other values, including those from concurrent
/// orders, in the same `RRset`. An empty set alone grants no delete permission.
///
/// # Errors
/// Stale or incomplete authority evidence, invalid operation or owner scope.
pub fn qualify(
    principal: &str,
    grant: &Grant,
    read: &Readback,
    delta: Delta,
    now: Time,
) -> Result<Proposal, PublicationError> {
    if principal != grant.principal
        || principal.is_empty()
        || grant.until <= now
        || read.route != grant.route
        || !grant.keys.contains(&read.key)
        || !valid_key(&read.key)
    {
        return Err(PublicationError::Scope);
    }
    let baseline = check_read(read, now)?;
    let satisfied = match &delta {
        Delta::Replace { values, ttl } => {
            if !grant.allow_rrset || read.key.kind == Kind::Txt {
                return Err(PublicationError::Scope);
            }
            if values.is_empty()
                || *ttl == 0
                || !values
                    .iter()
                    .all(|value| record_kind(value) == read.key.kind)
                || read.values.values().any(|owner| *owner != grant.owner)
            {
                return Err(PublicationError::Conflict);
            }
            read.ttl == Some(*ttl) && read.values.keys().eq(values.iter())
        }
        Delta::AddChallenge { value, ttl } => {
            challenge_scope(grant, read)?;
            if *ttl == 0 || read.ttl.is_some_and(|prior| prior != *ttl) {
                return Err(PublicationError::Conflict);
            }
            owns_challenge(read, grant.owner, *value)?
        }
        Delta::RemoveChallenge { value } => {
            challenge_scope(grant, read)?;
            !owns_challenge(read, grant.owner, *value)?
        }
    };
    Ok(if satisfied {
        Proposal::Satisfied(baseline)
    } else {
        Proposal::Change(Box::new(Change {
            key: read.key.clone(),
            route: read.route,
            owner: grant.owner,
            scope_epoch: read.scope_epoch,
            delegation: read.delegation,
            revision: read.revision.clone(),
            baseline,
            preserve: if let Delta::AddChallenge { value, .. } | Delta::RemoveChallenge { value } =
                &delta
            {
                read.values
                    .iter()
                    .filter(|(record, _)| **record != Record::Txt(*value))
                    .map(|(record, owner)| (record.clone(), *owner))
                    .collect()
            } else {
                Vec::new()
            },
            delta,
        }))
    })
}

impl Change {
    /// Effect material to bind to one approved operation and provider route.
    ///
    /// # Errors
    /// The material has no canonical representation.
    pub fn identity(&self) -> Result<Digest, PublicationError> {
        Digest::of("estate.dns-change", self).map_err(|_| PublicationError::Encoding)
    }

    /// Check the exact before-image immediately before using the provider's
    /// conditional mutation. Equality here does not replace the remote CAS.
    ///
    /// # Errors
    /// Expired evidence or changed `RRset`, zone, view, binding or revision.
    pub fn precondition(&self, read: &Readback, now: Time) -> Result<(), PublicationError> {
        if !self.matches(read)
            || read.revision != self.revision
            || check_read(read, now)? != self.baseline
        {
            return Err(PublicationError::Conflict);
        }
        Ok(())
    }

    /// Check authoritative configuration after an acknowledged or uncertain
    /// attempt. The caller must separately prove provider operation correlation.
    ///
    /// # Errors
    /// Unknown, stale or foreign observations, or the requested result has not
    /// been established under this authority.
    pub fn verify(&self, read: &Readback, now: Time) -> Result<Digest, PublicationError> {
        if !self.matches(read) || read.revision == self.revision {
            return Err(PublicationError::Unproved);
        }
        let evidence = check_read(read, now)?;
        let matched = match &self.delta {
            Delta::Replace { values, ttl } => {
                read.ttl == Some(*ttl)
                    && read.values.keys().eq(values)
                    && read.values.values().all(|owner| *owner == self.owner)
            }
            Delta::AddChallenge { value, ttl } => {
                read.ttl == Some(*ttl) && owns_challenge(read, self.owner, *value)?
            }
            Delta::RemoveChallenge { value } => !owns_challenge(read, self.owner, *value)?,
        };
        if !matched
            || self
                .preserve
                .iter()
                .any(|(record, owner)| read.values.get(record) != Some(owner))
        {
            return Err(PublicationError::Unproved);
        }
        Ok(evidence)
    }

    fn matches(&self, read: &Readback) -> bool {
        read.key == self.key
            && read.route == self.route
            && read.scope_epoch == self.scope_epoch
            && read.delegation == self.delegation
    }
}

fn owns_challenge(read: &Readback, owner: Digest, value: Digest) -> Result<bool, PublicationError> {
    match read.values.get(&Record::Txt(value)) {
        None => Ok(false),
        Some(actual) if *actual == owner => Ok(true),
        Some(_) => Err(PublicationError::Conflict),
    }
}

fn challenge_scope(grant: &Grant, read: &Readback) -> Result<(), PublicationError> {
    if !grant.allow_challenge
        || read.key.kind != Kind::Txt
        || !read.key.name.starts_with("_acme-challenge.")
    {
        return Err(PublicationError::Scope);
    }
    Ok(())
}

pub(super) fn check_read(read: &Readback, now: Time) -> Result<Digest, PublicationError> {
    if !read.authoritative
        || !read.complete
        || read.valid_until <= now
        || read.scope_epoch == 0
        || read.revision.is_empty()
        || read.values.is_empty() != read.ttl.is_none()
        || read.ttl == Some(0)
        || read
            .values
            .keys()
            .any(|record| record_kind(record) != read.key.kind)
    {
        return Err(PublicationError::Unknown);
    }
    Digest::of(
        "estate.dns-authoritative",
        &(
            &read.key,
            read.route,
            read.scope_epoch,
            read.delegation,
            &read.revision,
            read.ttl,
            read.values.iter().collect::<Vec<_>>(),
        ),
    )
    .map_err(|_| PublicationError::Encoding)
}

fn valid_key(key: &Key) -> bool {
    !key.view.is_empty()
        && absolute(&key.zone)
        && absolute(&key.name)
        && (key.name == key.zone
            || key
                .name
                .strip_suffix(&key.zone)
                .is_some_and(|prefix| prefix.ends_with('.')))
}

pub(super) fn absolute(name: &str) -> bool {
    name.len() <= 254
        && name.strip_suffix('.').is_some_and(|stem| {
            stem.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && label.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || matches!(byte, b'-' | b'_')
                    })
            })
        })
}

const fn record_kind(record: &Record) -> Kind {
    match record {
        Record::A(_) => Kind::A,
        Record::Aaaa(_) => Kind::Aaaa,
        Record::Txt(_) => Kind::Txt,
    }
}

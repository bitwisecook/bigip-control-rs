// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Versioned release channels and per-consumer rotation decisions.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{definitions::Digest, inventory::Time};
use serde::{Deserialize, Serialize};

use super::{Committed, ConditionalStore, History, HistoryError, ReceiptKind, fingerprint};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Channel {
    pub name: String,
    pub owner: Digest,
    pub definition: Digest,
    pub export: String,
    pub authority: String,
}

impl Channel {
    /// Immutable selection scope for a release channel.
    ///
    /// # Errors
    /// Empty scope or unrepresentable material.
    pub fn identity(&self) -> Result<Digest, HistoryError> {
        if self.name.is_empty() || self.export.is_empty() || self.authority.is_empty() {
            return Err(HistoryError::Ineligible);
        }
        fingerprint("estate.release-channel", self)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Head {
    pub version: u64,
    pub projection: Digest,
    pub changed_fields: BTreeSet<String>,
}

/// One owner-authorised side-by-side promotion. The fields describe the exact
/// reviewed difference from the previous acknowledged release.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Promotion {
    pub channel: Channel,
    pub owner_run: Digest,
    pub expected_version: Option<u64>,
    pub projection: Digest,
    pub changed_fields: BTreeSet<String>,
    pub approval: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConsumerPin {
    Fixed(Digest),
    Tracked {
        channel: Channel,
        installed: Digest,
        installed_channel_version: u64,
        allowed_fields: BTreeSet<String>,
        valid_until: Time,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Decision {
    Fixed(Digest),
    Current(Digest),
    NeedsApproval(Digest),
    Successor {
        installed: Digest,
        proposed: Digest,
        channel_version: u64,
    },
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Channels {
    heads: BTreeMap<Digest, Head>,
    predecessors: BTreeMap<Digest, (u64, Digest)>,
}

impl<S: ConditionalStore> History<S> {
    /// Promote an independently verified release. Existing consumer edges and
    /// pinned jobs stay on the original version until a new admission succeeds.
    ///
    /// # Errors
    /// Unknown or stale owner and channel head, incomplete owner proof,
    /// incompatible projection, or attempted in-place overwrite.
    pub fn promote_channel(
        &mut self,
        version: u64,
        transition: Digest,
        promotion: &Promotion,
        now: Time,
    ) -> Result<Committed, HistoryError> {
        let identity = promotion.channel.identity()?;
        self.commit(
            version,
            transition,
            "estate.release-promote",
            promotion,
            |image, next| {
                let run = image.current(&promotion.owner_run)?;
                let channel = &promotion.channel;
                if run.deployment != channel.owner {
                    return Err(HistoryError::Ineligible);
                }
                let prior = image.channels.heads.get(&identity);
                if prior.map(|head| head.version) != promotion.expected_version {
                    return Err(HistoryError::Stale);
                }
                let proposed = image
                    .shared
                    .active_projection(promotion.projection, now.0)?;
                if proposed.owner != channel.owner
                    || proposed.definition != channel.definition
                    || proposed.export != channel.export
                    || proposed.native.authority != channel.authority
                {
                    return Err(HistoryError::Conflict);
                }
                if let Some(prior) = prior {
                    let current = image.shared.projection(prior.projection)?;
                    if current.native == proposed.native
                        || current.representation != proposed.representation
                        || promotion.changed_fields.is_empty()
                    {
                        return Err(HistoryError::Conflict);
                    }
                }
                if let Some(prior) = prior {
                    image
                        .channels
                        .predecessors
                        .insert(identity, (prior.version, prior.projection));
                }
                image.channels.heads.insert(
                    identity,
                    Head {
                        version: next,
                        projection: promotion.projection,
                        changed_fields: promotion.changed_fields.clone(),
                    },
                );
                Ok(ReceiptKind::Updated(identity))
            },
        )
    }

    /// Select a possible successor without editing an accepted consumer or
    /// releasing its existing use. Missing delegation requests explicit approval.
    ///
    /// # Errors
    /// Unknown channel or invalid/expired installation proof.
    pub fn plan_rotation(
        &mut self,
        pin: &ConsumerPin,
        now: Time,
    ) -> Result<Decision, HistoryError> {
        let (_, image) = self.read_image()?;
        match pin {
            ConsumerPin::Fixed(projection) => Ok(Decision::Fixed(*projection)),
            ConsumerPin::Tracked {
                channel,
                installed,
                installed_channel_version,
                allowed_fields,
                valid_until,
            } => {
                let head = image
                    .channels
                    .heads
                    .get(&channel.identity()?)
                    .ok_or(HistoryError::Ineligible)?;
                image.shared.active_projection(head.projection, now.0)?;
                if head.projection == *installed {
                    return Ok(Decision::Current(*installed));
                }
                // The latest transition's field set is safe only when measured
                // against the release the consumer actually accepted.
                let previous = image.channels.predecessors.get(&channel.identity()?);
                if *valid_until <= now
                    || previous != Some(&(*installed_channel_version, *installed))
                    || !head.changed_fields.is_subset(allowed_fields)
                {
                    return Ok(Decision::NeedsApproval(head.projection));
                }
                Ok(Decision::Successor {
                    installed: *installed,
                    proposed: head.projection,
                    channel_version: head.version,
                })
            }
        }
    }
}

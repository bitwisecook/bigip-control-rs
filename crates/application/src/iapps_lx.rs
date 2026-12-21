// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Evidence about iApps LX workload blocks.

use std::fmt;

use bigip_call::{Class, Problem};
use serde::{Deserialize, Serialize};

pub use bigip_planner::iapps_lx::{KIND, Lifecycle, Retirement, STATE, State};

/// A block UUID, used as a single path segment on its device.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct BlockId(String);

impl BlockId {
    /// Parses an iApps LX block UUID.
    ///
    /// # Errors
    /// An invalid block identifier.
    pub fn parse(id: &str) -> Result<Self, Problem> {
        if bigip_call::is_uuid(id) {
            return Ok(Self(id.to_ascii_lowercase()));
        }
        Err(Problem::new(
            Class::Invalid,
            "bigip.key.invalid",
            "expected an iApps LX block UUID",
        ))
    }

    /// The UUID in its canonical lowercase form.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<BlockId> for String {
    fn from(id: BlockId) -> Self {
        id.0
    }
}

impl TryFrom<String> for BlockId {
    type Error = Problem;

    fn try_from(id: String) -> Result<Self, Problem> {
        Self::parse(&id)
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An installed iApps LX template reviewed for a new workload instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewedTemplate {
    /// The installed template UUID.
    pub id: BlockId,
    /// Its generation on the target appliance.
    pub generation: u64,
}

/// Read evidence about one LX workload block. This does not contain
/// processor URLs or the values of input and output properties.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    /// The ID verified on the bound device.
    pub id: BlockId,
    /// The block name.
    pub name: String,
    /// The block generation where reported.
    pub generation: Option<u64>,
    /// The block's state.
    pub state: State,
    /// The local template ID, if the block reported a recognised reference.
    pub base: Option<BlockId>,
    /// The input IDs visible through the block schema.
    pub inputs: Vec<String>,
}

impl Block {
    /// The block service does not describe the full effect of its processors.
    #[must_use]
    pub const fn coverage_complete(&self) -> bool {
        false
    }
}

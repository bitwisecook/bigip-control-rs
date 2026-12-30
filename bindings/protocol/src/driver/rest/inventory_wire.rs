// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Shared inventory request and reply shapes for native and browser bindings.

use std::{collections::BTreeSet, num::NonZeroUsize};

use bigip_control::{
    Kind,
    managed::{InventoryRequest, ProjectedInventory},
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryInput {
    authority: String,
    kind: String,
    partition: String,
    #[serde(default)]
    fields: BTreeSet<String>,
    page_size: NonZeroUsize,
    max_rows: NonZeroUsize,
}

/// Decodes the common inventory selection.
///
/// # Errors
/// A required field is missing or has an invalid value.
pub fn selection(input: Value) -> Result<InventoryRequest, serde_json::Error> {
    let input: InventoryInput = serde_json::from_value(input)?;
    Ok(InventoryRequest {
        authority: input.authority,
        kind: Kind::new(&input.kind),
        partition: input.partition,
        fields: input.fields,
        page_size: input.page_size,
        max_rows: input.max_rows,
    })
}

/// Encodes typed rows without losing integer generations.
#[must_use]
pub fn output(inventory: &ProjectedInventory) -> Value {
    crate::projected_inventory::document(inventory)
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The communities, traps and users of `sys snmp`.

use bigip_call::{Class, Problem};
use bigip_object::Kind;
use bigip_planner::{Change, Operation};

pub(crate) fn is_entry(kind: &Kind) -> bool {
    matches!(
        kind.path().as_str(),
        "sys/snmp/communities" | "sys/snmp/traps" | "sys/snmp/users"
    )
}

/// Refuses a new entry that is not in `/Common`. No lab run has shown one in
/// another folder.
pub(crate) fn check(op: &Operation) -> Result<(), Problem> {
    let name = op.target.name.as_deref().unwrap_or_default();
    let short = name.strip_prefix("/Common/").unwrap_or_default();
    if !is_entry(&op.target.kind)
        || !matches!(op.change, Change::Create(_))
        || !short.is_empty() && !short.contains('/')
    {
        return Ok(());
    }
    Err(Problem::new(
        Class::Unsupported,
        "bigip.units.field",
        format!("the name of a new entry of SNMP is /Common/NAME, and not {name}"),
    )
    .target(op.target.to_string()))
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The rules that the host generators share: the names of kinds and fields in
//! a host, the description of each item, and the check for two items with
//! one name.
//!
//! - A host name is the snake case of the catalogue name: `ltm/pool` is
//!   `ltm_pool`, and `load-balancing-mode` is `load_balancing_mode`. The host
//!   adds its own prefix to the name of a kind.
//! - A field with a name that the host keeps, such as `id` in Terraform, gets
//!   the suffix `_value`.
//! - The key of a part is `name`, so a field of a part kind with that name
//!   gets the suffix too.

use std::{collections::BTreeMap, fmt::Write as _};

use bigip_control_generator::{Field, Interface, Kind};

/// The snake case of a catalogue name. A name that starts with a digit gets
/// the prefix `n`, as in the bindings.
pub(crate) fn snake(id: &str) -> String {
    let mut out = id
        .split(['-', '/', '_', '.', ':'])
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join("_");
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'n');
    }
    out
}

/// The name of a field in a host that keeps the names in `reserved`.
pub(crate) fn field(id: &str, reserved: &[&str]) -> String {
    let name = snake(id);
    if reserved.contains(&name.as_str()) {
        format!("{name}_value")
    } else {
        name
    }
}

/// The text of a description: the display name or the ID, the summary and
/// the unit. The schema of each host gives the default and the facts of the
/// device, so the text does not.
fn describe(display: Option<&str>, id: &str, summary: Option<&str>, unit: Option<&str>) -> String {
    let mut text = display.unwrap_or(id).to_owned();
    text.push('.');
    if let Some(summary) = summary {
        text.push(' ');
        text.push_str(summary);
    }
    if let Some(unit) = unit {
        let _ = write!(text, " Unit: {unit}.");
    }
    text
}

/// The description of a kind.
pub(crate) fn kind_text(kind: &Kind) -> String {
    describe(
        kind.display.as_deref(),
        &kind.id,
        kind.summary.as_deref(),
        None,
    )
}

/// The description of a field.
pub(crate) fn field_text(field: &Field) -> String {
    describe(
        field.display.as_deref(),
        &field.label,
        field.summary.as_deref(),
        field.unit.as_deref(),
    )
}

/// The part kind of a parts field.
pub(crate) fn part<'i>(interface: &'i Interface, field: &Field) -> Result<&'i Kind, String> {
    field
        .to
        .first()
        .and_then(|id| interface.kind(id))
        .ok_or_else(|| format!("the parts field {} names no kind", field.id))
}

/// The names of one scope. Two items with one name are a conflict.
pub(crate) struct Scope<'s> {
    scope: &'s str,
    seen: BTreeMap<String, String>,
}

impl<'s> Scope<'s> {
    pub(crate) fn new(scope: &'s str) -> Self {
        Self {
            scope,
            seen: BTreeMap::new(),
        }
    }

    /// Adds the name of an item, and gives the name back.
    pub(crate) fn add(&mut self, item: &str, name: String) -> Result<String, String> {
        if let Some(other) = self.seen.insert(name.clone(), item.to_owned()) {
            return Err(format!(
                "in {}, {other} and {item} are both {name}",
                self.scope
            ));
        }
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_are_snake_case_and_keep_the_reserved_names() {
        assert_eq!(snake("ltm/profile/client-ssl"), "ltm_profile_client_ssl");
        assert_eq!(snake("load-balancing-mode"), "load_balancing_mode");
        assert_eq!(snake("3des"), "n3des");
        assert_eq!(field("id", &["id"]), "id_value");
        assert_eq!(field("ratio", &["id"]), "ratio");
        let mut scope = Scope::new("ltm/pool");
        scope.add("a-b", "a_b".into()).unwrap();
        assert_eq!(
            scope.add("a_b", "a_b".into()).unwrap_err(),
            "in ltm/pool, a-b and a_b are both a_b"
        );
    }
}

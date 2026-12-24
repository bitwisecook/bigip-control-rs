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
//! - A host offers a field only if the planner has it. Else a create would
//!   work, and each later run could not read the object back to compare it.
//! - The key of a part is `name`, so a field of a part kind with that name
//!   gets the suffix too.

use std::{collections::BTreeMap, fmt::Write as _};

use bigip_control_generator::{Field, Form, Interface, Kind};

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

/// The text of a field that only a new part can have.
pub(crate) const NEW_PART_ONLY: &str =
    "Only for a new entry. To change it, delete the entry and add it again.";

/// The fields of a kind that a host offers. The catalogue has more fields than
/// the schema that the planner reads and compares, so the schema decides. A
/// secret stays: it goes as a token, and no read gives it back.
pub(crate) fn fields(kind: &Kind) -> Vec<Field> {
    let Some(schema) = bigip_adaptor::schema().get(&bigip_object::Kind::new(&kind.id)) else {
        return kind.fields.clone();
    };
    let offered = kind.fields.iter().filter_map(|field| {
        // The name of the entry already says which profile it is.
        if *kind.id == *"ltm/virtual/profiles" && *field.id == *"profile" {
            return None;
        }
        if field.form == Form::Parts || field.secret || *field.id == *bigip_adaptor::CODE {
            return Some(field.clone());
        }
        let planned = schema.fields.iter().find(|f| *f.name == *field.id)?;
        let mut field = field.clone();
        field.device |= planned.device;
        field.replace_only |= planned.fixed;
        Some(field)
    });
    offered.collect()
}

/// The part kind of a parts field.
pub(crate) fn part<'i>(interface: &'i Interface, field: &Field) -> Result<&'i Kind, String> {
    let part = field.to.first().and_then(|id| interface.kind(id));
    part.ok_or_else(|| format!("the parts field {} names no kind", field.id))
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
    fn a_host_offers_only_what_the_planner_reads() {
        let interface = Interface::built().unwrap();
        let fields = |id: &str| fields(interface.kind(id).unwrap());
        let find = |id: &str, name: &str| fields(id).into_iter().find(|f| *f.id == *name);
        assert!(find("ltm/pool", "tm-partition").is_none());
        assert!(find("ltm/pool", "load-balancing-mode").is_some());
        assert!(find("ltm/profile/client-ssl", "passphrase").is_some());
        assert!(find("ltm/node", "address").unwrap().replace_only);
        let profiles = find("ltm/virtual", "profiles").unwrap();
        assert_eq!(profiles.form, Form::Parts);
        assert!(find("ltm/profile/client-ssl", "cert-key-chain").is_some());
        assert!(find("ltm/node", "fqdn").unwrap().replace_only);
        let profile = part(&interface, &profiles).unwrap();
        assert_eq!(&*profile.id, "ltm/virtual/profiles");
        assert!(profile.fields.iter().any(|f| &*f.id == "context"));
    }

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

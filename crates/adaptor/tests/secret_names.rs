// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Each property of the catalogue with a name like that of a secret is marked as
//! a secret, is not free text, or has a reason in `fixtures/secrets/names.toml`.

use std::collections::{BTreeMap, BTreeSet};

use bigip_adaptor::catalogue;
use bigip_call::secret::is_secret;
use bigip_object::catalogue::Part;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Names {
    /// The reason for each name that is not a secret in any kind.
    names: BTreeMap<String, String>,
    /// The reason for each property that is not a secret, by kind and path.
    properties: BTreeMap<String, String>,
}

fn sounds_secret(name: &str) -> bool {
    let name = name.replace(['-', '_'], "").to_lowercase();
    let name = name.strip_suffix("encrypted").unwrap_or(&name);
    let endings = [
        "key",
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "pw",
        "pwd",
        "community",
        "credential",
        "credentials",
    ];
    endings.iter().any(|ending| name.ends_with(ending))
}

#[test]
fn no_property_with_the_name_of_a_secret_is_without_a_mark_or_a_reason() {
    let text = include_str!("../../../fixtures/secrets/names.toml");
    let known: Names = toml::from_str(text).unwrap();
    let mut open = BTreeSet::new();
    let mut marked = 0;
    for record in ["field", "member"] {
        for property in catalogue().records_of(Part::Model, record) {
            let (kind, path) = property.id.split_once('#').unwrap();
            let name = path.rsplit('/').next().unwrap();
            if !sounds_secret(name) {
                continue;
            }
            if is_secret(kind, name) {
                marked += 1;
                continue;
            }
            // A link, a number, a switch or a block does not hold a secret.
            let form = property.get("form").unwrap_or("text");
            let is_text = matches!(form, "text" | "list") && property.get("keywords").is_none();
            if is_text
                && !known.names.contains_key(name)
                && !known.properties.contains_key(&*property.id)
            {
                open.insert(property.id.to_string());
            }
        }
    }
    assert!(marked > 100, "{marked}");
    assert!(
        open.is_empty(),
        "give each a mark in bigip-call, a link in the catalogue, or a reason: {open:#?}"
    );
    for name in known.names.keys() {
        assert!(!is_secret("ltm/pool", name), "{name} has a mark");
    }
}

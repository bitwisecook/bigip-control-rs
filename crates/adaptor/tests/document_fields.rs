// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The native objects and fields that the types of a DO document name are in
//! the catalogue of the native kinds.

use std::collections::{BTreeMap, BTreeSet};

use bigip_adaptor::catalogue;
use bigip_application::document::{Schema, Shape};
use bigip_object::catalogue::{Part, Record};

/// The start of fields that F5 documents, and that the catalogue does not have
/// yet. A document can give their values, but no driver reads them typed.
const NOT_YET: [&str; 19] = [
    "asm/advanced-settings#value",
    "net/routing/as-path/entries#regex",
    "net/routing/route-map/entries#match/ipv4",
    "net/routing/route-map/entries#match/ipv6",
    "security/dos/device-config#dns-security",
    "security/dos/device-config#dos-device-vector/per-dst-ip-",
    "security/dos/device-config#dos-device-vector/scrubbing-",
    "security/dos/device-config#dos-device-vector/state",
    "security/dos/device-config#dos-device-vector/suspicious",
    "security/dos/device-config#dos-device-vector/threshold-mode",
    "security/dos/device-config#dos-device-vector/tscookie",
    "security/dos/device-config#dos-device-vector/valid-domains",
    "security/dos/device-config#dynamic-signatures/dns",
    "security/dos/device-config#dynamic-signatures/network",
    "security/dos/device-config#dns-dos-mitigation-percentage",
    "security/dos/device-config#network-dos-mitigation-percentage",
    "security/dos/device-config#sip-dos-mitigation-percentage",
    "security/dos/device-config#syn-cookie-",
    "security/dos/device-config#tscookie-vlans",
];

struct Native {
    kinds: BTreeSet<String>,
    fields: BTreeMap<String, Record>,
}

impl Native {
    fn read() -> Self {
        let kinds = catalogue().kinds();
        let records = ["field", "member"]
            .into_iter()
            .flat_map(|record| catalogue().records_of(Part::Model, record));
        Self {
            kinds: kinds.iter().map(|kind| kind.id.to_string()).collect(),
            fields: records.map(|r| (r.id.to_string(), r.clone())).collect(),
        }
    }

    /// Whether the catalogue has the field. The name of an object or of an entry
    /// has no record of its own in every kind.
    fn has(&self, field: &str) -> bool {
        let (kind, path) = field.split_once('#').unwrap();
        let owner = path.strip_suffix("/name");
        self.fields.contains_key(field)
            || path == "name" && self.kinds.contains(kind)
            || owner.is_some_and(|owner| self.fields.contains_key(&format!("{kind}#{owner}")))
    }
}

/// Each property with its native fields. `place` is the field of the property
/// that has the block.
fn walk<'a>(
    schema: &'a Schema,
    shape: &'a Shape,
    path: &str,
    place: &str,
    visit: &mut impl FnMut(&str, &'a Shape, &str),
) {
    let mut own = place.to_owned();
    for field in &shape.field {
        own = if field.starts_with('/') {
            format!("{place}{field}")
        } else {
            field.clone()
        };
        visit(path, shape, &own);
    }
    if let Some(class) = &shape.class
        && path.contains('.')
        && path.split('.').next() != Some("Device")
        && path.split('.').next() != Some("DO")
    {
        walk(schema, &schema.classes[class], path, &own, visit);
    }
    for (name, property) in &shape.properties {
        walk(schema, property, &format!("{path}.{name}"), &own, visit);
    }
    for part in shape.of.shapes().iter().chain(shape.others.as_deref()) {
        walk(schema, part, path, &own, visit);
    }
    for variant in shape.variants.iter().flat_map(|v| v.of.values()) {
        walk(schema, variant, path, &own, visit);
    }
}

#[test]
fn each_native_field_of_a_document_is_in_the_catalogue() {
    let schema = Schema::onboarding();
    let native = Native::read();
    let mut count = 0;
    let mut wrong = BTreeSet::new();
    for (name, class) in &schema.classes {
        let variants = class.variants.iter().flat_map(|v| v.of.values());
        for object in variants.chain([class]).flat_map(|shape| &shape.objects) {
            if !native.kinds.contains(&object.kind) {
                wrong.insert(format!("{name}: no kind {}", object.kind));
            }
        }
        if class.objects.is_empty() && class.variants.is_none() {
            continue;
        }
        walk(schema, class, name, "", &mut |path, shape, field| {
            count += 1;
            if !native.has(field) && !NOT_YET.iter().any(|known| field.starts_with(known)) {
                wrong.insert(format!("{path}: no field {field}"));
            }
            let Some(record) = native.fields.get(field) else {
                return;
            };
            let words: Vec<_> = record.get("keywords").unwrap_or("").split(',').collect();
            let unknown = shape.flag.iter().chain(shape.native_words.values());
            for word in unknown.filter(|word| !words.contains(&word.as_str())) {
                if record.get("closed") == Some("true") {
                    wrong.insert(format!(
                        "{path}: {field} has no word {word}, only {words:?}"
                    ));
                }
            }
        });
    }
    assert!(count > 400, "{count}");
    assert_eq!(wrong, BTreeSet::new());
}

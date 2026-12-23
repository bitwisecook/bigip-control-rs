// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Coverage of the Security menu of the GUI (layers.md "Coverage of the
//! GUI"): each control in the catalogue resolves to a field ID. The records
//! come from a scan or a capture of the pages, in a pack.

use std::collections::BTreeSet;

use bigip_adaptor::catalogue;
use bigip_catalogue::{Form, Input, compile_private, own_inputs};
use bigip_object::catalogue::{Catalogue, Part};

/// What is wrong with the coverage records, by record.
fn gaps(catalogue: &Catalogue) -> Vec<String> {
    let mut gaps = Vec::new();
    let mut seen = BTreeSet::new();
    for record in catalogue.records_of(Part::Waf, "gui-control") {
        let mut gap = |why: &str| gaps.push(format!("{}: {why}", record.id));
        let fact = |name: &str| record.get(name).filter(|value| !value.is_empty());
        for name in ["page", "control", "build"] {
            if fact(name).is_none() {
                gap(&format!("no {name}"));
            }
        }
        if !seen.insert((fact("build"), fact("page"), fact("control"))) {
            gap("a second record of this control");
        }
        let Some(id) = fact("field") else {
            gap("no field ID");
            continue;
        };
        let (kind, field) = id
            .split_once('#')
            .map_or((id, None), |(kind, field)| (kind, Some(field)));
        match (catalogue.kind(kind), field) {
            (None, _) => gap(&format!("no kind {kind}")),
            (Some(entry), Some(field)) if !entry.fields.iter().any(|f| *f.name == *field) => {
                gap(&format!("no field {id}"));
            }
            _ => {}
        }
    }
    gaps
}

#[test]
fn every_gui_control_in_the_catalogue_has_a_field_id() {
    assert_eq!(gaps(catalogue()), [""; 0]);
}

#[test]
fn a_control_without_a_field_id_is_a_gap() {
    let waf = include_str!("../../../catalogue/waf.toml");
    let record = |id: &str, control: &str, field: &str| {
        format!(
            "[[record]]\npart = \"waf\"\nrecord = \"gui-control\"\nid = \"{id}\"\n\
             [record.facts]\nbuild = \"0.0.0\"\npage = \"a page\"\ncontrol = \"{control}\"\n{field}\n"
        )
    };
    let pack = [
        "[source]\nname = \"gui\"\norigin = \"a test\"\nscope = \"private\"\nlayer = \"reviewed\"\n"
            .to_owned(),
        record("good", "a", "field = \"asm/policy#enforcement-mode\""),
        record("part", "b", "field = \"asm/policy/url#is-allowed\""),
        record("make", "c", "field = \"asm/policy/url\""),
        record("elsewhere", "d", "field = \"ltm/pool#description\""),
        record("again", "a", "field = \"asm/policy#description\""),
        record("no-id", "e", ""),
        record("no-field", "f", "field = \"asm/policy#not-known\""),
        record("no-kind", "g", "field = \"asm/not-known#name\""),
        record("no-control", "", "field = \"asm/policy#description\""),
    ]
    .concat();
    let input = |name: &str, scope: &str, text: &str| Input {
        name: name.into(),
        form: Form::Pack,
        origin: "a test".into(),
        scope: scope.into(),
        bytes: text.as_bytes().to_vec(),
    };
    let mut public = own_inputs();
    public.push(input("waf.toml", "public", waf));
    let private = [input("gui.toml", "private", &pack)];
    let mut found = gaps(&compile_private(&public, &private).unwrap());
    found.sort();
    let second = found
        .iter()
        .filter(|gap| gap.ends_with("a second record of this control"));
    assert_eq!(second.count(), 1);
    found.retain(|gap| !gap.ends_with("a second record of this control"));
    assert_eq!(
        found,
        [
            "no-control: no control",
            "no-field: no field asm/policy#not-known",
            "no-id: no field ID",
            "no-kind: no kind asm/not-known",
        ]
    );
}

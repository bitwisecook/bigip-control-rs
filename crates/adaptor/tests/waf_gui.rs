// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Coverage of the Security menu of the GUI (layers.md "Coverage of the
//! GUI"): each control in the catalogue resolves to a field ID. The records
//! come from a scan or a capture of the pages, in a pack.

use std::collections::{BTreeMap, BTreeSet};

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

/// The catalogue with one more private pack.
fn with(pack: &str) -> Catalogue {
    let input = |name: &str, scope: &str, text: &str| Input {
        name: name.into(),
        form: Form::Pack,
        origin: "a test".into(),
        scope: scope.into(),
        bytes: text.as_bytes().to_vec(),
    };
    let mut public = own_inputs();
    public.push(input(
        "waf.toml",
        "public",
        include_str!("../../../catalogue/waf.toml"),
    ));
    compile_private(&public, &[input("gui.toml", "private", pack)]).unwrap()
}

#[test]
fn every_gui_control_in_the_catalogue_has_a_field_id() {
    assert_eq!(gaps(catalogue()), [""; 0]);
}

/// Each control that LAB-45 found is either in a record with a field, or in
/// the reviewed list of the gaps.
#[test]
fn each_control_of_the_lab_scan_has_a_field_or_is_a_known_gap() {
    #[derive(serde::Deserialize)]
    struct Known {
        gap: Vec<Gap>,
    }
    #[derive(serde::Deserialize)]
    struct Gap {
        verdict: String,
        part: Option<String>,
        page: String,
        controls: Vec<String>,
    }
    const FOUND: usize = 416;

    let scan = with(include_str!(
        "../../../docs/lab-results/waf-gui-controls-21.1.0.4.toml"
    ));
    assert_eq!(gaps(&scan), [""; 0]);
    let mut all: BTreeSet<(String, String)> = scan
        .records_of(Part::Waf, "gui-control")
        .map(|record| {
            let fact = |name| record.get(name).unwrap_or_default();
            let control = fact("control");
            let control = control.strip_prefix("$ctrl.").unwrap_or(control);
            (fact("page").to_owned(), control.to_owned())
        })
        .collect();

    let known: Known = toml::from_str(include_str!(
        "../../../docs/lab-results/waf-gui-gaps-21.1.0.4.toml"
    ))
    .unwrap();
    let mut count = BTreeMap::<_, usize>::new();
    for gap in &known.gap {
        assert_eq!(gap.part.is_some(), gap.verdict == "setting", "{}", gap.page);
        *count.entry(gap.verdict.as_str()).or_default() += gap.controls.len();
        for control in &gap.controls {
            assert!(
                all.insert((gap.page.clone(), control.clone())),
                "{} {control} is there twice",
                gap.page
            );
        }
    }
    assert_eq!(all.len(), FOUND);
    assert_eq!(
        count,
        BTreeMap::from([
            ("action", 9),
            ("covered", 1),
            ("page", 29),
            ("setting", 288),
            ("unclear", 7),
        ])
    );
}

#[test]
fn a_control_without_a_field_id_is_a_gap() {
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
    let mut found = gaps(&with(&pack));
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

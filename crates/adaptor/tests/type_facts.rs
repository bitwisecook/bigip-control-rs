// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Each row of `tools/type-facts.tsv` has its effect in the catalogue, or a
//! reason in `fixtures/typing/no-effect.tsv`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use bigip_adaptor::catalogue;
use bigip_object::catalogue::Part;

type Facts<'a> = BTreeMap<&'a str, &'a str>;

fn words(text: &str, separator: char) -> BTreeSet<String> {
    let words = text.split(separator).filter(|word| !word.is_empty());
    words.map(str::to_lowercase).collect()
}

/// The words of a row. A word with a space is in quotation marks.
fn asked_words(value: &str) -> BTreeSet<String> {
    let parts = value.split('"').enumerate();
    parts
        .flat_map(|(at, part)| {
            let is_quoted = at % 2 == 1;
            words(part, if is_quoted { '"' } else { ' ' })
        })
        .collect()
}

fn has_effect(facts: &Facts<'_>, entry: Option<&Facts<'_>>, form: &str, value: &str) -> bool {
    let fact = |name: &str| facts.get(name).copied().unwrap_or_default();
    let (form, items) = form.split_once(':').unwrap_or((form, ""));
    match form {
        "open" | "closed" => {
            let known = words(fact("keywords"), ',');
            let mut asked = asked_words(value).into_iter();
            let has_words = asked
                .all(|word| word == "none" || word == fact("default") || known.contains(&word));
            has_words && (form == "open" || fact("closed") == "true" || fact("form") == "flag")
        }
        "unit" | "default" => fact(form) == value,
        "device" => fact("device") == "true",
        "reviewed" => true,
        "mention" => fact("mention") == "true" && fact("to") == value,
        "rest" => fact("name") == value,
        _ => {
            let to = |facts: &Facts<'_>| words(facts.get("to").copied().unwrap_or_default(), ',');
            let targets = words(value, ' ');
            // Where the entries of a list have members, their name has the links.
            let is_entry = matches!(form, "list" | "links") && fact("form") == "blocks";
            match entry {
                Some(entry) if is_entry => targets.is_subset(&to(entry)),
                _ => {
                    fact("form") == form
                        && (items.is_empty() || fact("items") == items)
                        && targets.is_subset(&to(facts))
                }
            }
        }
    }
}

#[test]
fn each_row_of_the_table_has_an_effect() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
    let mut known: BTreeMap<&str, Facts<'_>> = BTreeMap::new();
    for part in [Part::Rest, Part::Model] {
        for record in ["field", "member"] {
            for found in catalogue().records_of(part, record) {
                let facts = known.entry(&found.id).or_default();
                facts.extend(found.facts.iter().map(|(name, value)| (&**name, &**value)));
            }
        }
    }
    let table = read("tools/type-facts.tsv");
    let accepted = read("fixtures/typing/no-effect.tsv");
    let mut accepted: BTreeMap<(&str, &str), &str> = accepted
        .lines()
        .skip(1)
        .map(|line| {
            let mut cells = line.splitn(3, '\t');
            let mut cell = || cells.next().unwrap();
            ((cell(), cell()), cell())
        })
        .collect();
    assert!(accepted.values().all(|reason| !reason.is_empty()));

    let mut without = Vec::new();
    let rows = table.lines().filter(|line| !line.starts_with('#')).skip(1);
    for line in rows {
        let [place, form, value] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!("three cells: {line}");
        };
        let entry = format!("{place}/name");
        let entry = known.get(entry.as_str());
        let effect = known
            .get(place)
            .is_some_and(|facts| has_effect(facts, entry, form, value));
        let is_accepted = accepted.remove(&(place, form)).is_some();
        if !effect && !is_accepted {
            without.push(line);
        }
    }
    assert!(accepted.is_empty(), "not in the table: {accepted:?}");
    assert!(
        without.is_empty(),
        "these rows have no effect:\n{}",
        without.join("\n")
    );
}

#[test]
fn a_word_in_quotation_marks_keeps_its_space() {
    let asked = asked_words(r#"fast "very slow" off"#);
    assert_eq!(asked, words("fast,very slow,off", ','));
}

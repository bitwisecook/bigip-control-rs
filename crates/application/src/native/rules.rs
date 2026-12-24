// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The rules of an LTM policy in a document. A condition or an action is one line
//! in the words of tmsh, or a map from its type to its other words. A word that
//! names an object can refer to a component.

use bigip_call::Problem;
use bigip_object::{Form, Kind, ObjectRef, Schema};
use bigip_planner::policy_text::{self, ACTIONS, CONDITIONS, RULE, Term};
use serde_json::{Map, Value as Json};

use super::invalid;

const POLICY: &str = "ltm/policy";
const FIELDS: [&str; 2] = [CONDITIONS, ACTIONS];

/// The rules with each reference to a component replaced by the name that `name`
/// gives for a word, its kinds and its value.
pub(super) fn resolved(
    key: &ObjectRef,
    rules: &Json,
    mut name: impl FnMut(&str, &[Kind], &Json) -> Result<Json, Problem>,
) -> Result<Json, Problem> {
    let mut rules = rules.clone();
    if key.kind.path() != POLICY {
        return Ok(rules);
    }
    let all = rules.as_object_mut().into_iter().flatten();
    let items = all
        .flat_map(|(_, rule)| rule.as_object_mut().into_iter().flatten())
        .filter(|(field, _)| FIELDS.contains(&field.as_str()))
        .flat_map(|(_, items)| items.as_array_mut().into_iter().flatten())
        .flat_map(|item| item.as_object_mut().into_iter().flatten())
        .flat_map(|(_, words)| words.as_object_mut().into_iter().flatten());
    for (word, value) in items {
        let kinds = policy_text::object_kinds(word);
        if !kinds.is_empty() {
            let kinds: Vec<_> = kinds.iter().map(|kind| Kind::new(kind)).collect();
            *value = name(word, &kinds, value)?;
        }
    }
    Ok(rules)
}

/// Whether the field of an entry has the conditions or the actions of a rule.
pub(super) fn is_text(kind: &Kind, field: &str) -> bool {
    policy_text::is_policy_text(kind, field)
}

/// Checks that a rule states its place. The device gives the ordinal 0 to a rule
/// without one, also when another rule has it.
pub(super) fn check(kind: &Kind, name: &str, fields: &Map<String, Json>) -> Result<(), Problem> {
    if kind.path() == RULE && !fields.contains_key("ordinal") {
        return Err(invalid(format!(
            "rule {name} needs its ordinal, which gives its place among the rules"
        )));
    }
    Ok(())
}

/// The text of the conditions or the actions of a rule.
pub(super) fn text(
    rule: &str,
    field: &str,
    items: &Json,
    schema: &Schema,
) -> Result<String, Problem> {
    let refuse = |why: String| invalid(format!("rule {rule} {field}: {why}"));
    let items = items
        .as_array()
        .ok_or_else(|| refuse("needs a list".into()))?;
    let terms = items
        .iter()
        .map(|item| {
            let term = match item {
                Json::String(line) => policy_text::term(field, line),
                Json::Object(item) => term(field, item),
                _ => Err("an item is a line of text or a map from its type".into()),
            }?;
            known(field, &term, schema)?;
            Ok(term)
        })
        .collect::<Result<Vec<_>, String>>()
        .map_err(refuse)?;
    Ok(policy_text::text(&terms))
}

fn term(field: &str, item: &Map<String, Json>) -> Result<Term, String> {
    let mut all = item.iter();
    let (Some((kind, words)), None) = (all.next(), all.next()) else {
        return Err("an item has one type, such as `forward`".into());
    };
    let mut term = Term::default();
    term.flag(kind);
    let words = match words {
        Json::Null => return Ok(term),
        Json::Object(words) => words,
        _ => return Err(format!("{kind} needs a map of its words")),
    };
    for (word, value) in words {
        let scalar = |value: &Json| match value {
            Json::String(text) if !text.contains(['\n', '\r']) => Ok(text.clone()),
            Json::Number(number) => Ok(number.to_string()),
            _ => Err(format!("{word} needs one line of text or a number")),
        };
        match (policy_text::takes_value(field, word), value) {
            (false, Json::Bool(true)) => term.flag(word),
            (false, _) => return Err(format!("{word} stands alone, so its value is true")),
            (true, Json::Array(values)) if word == "values" => {
                term.set(word, values.iter().map(scalar).collect::<Result<_, _>>()?);
            }
            (true, value) => term.set(word, vec![scalar(value)?]),
        }
    }
    Ok(term)
}

/// Refuses a word that the catalogue does not have.
fn known(field: &str, term: &Term, schema: &Schema) -> Result<(), String> {
    let Some(kind) = schema.get(&Kind::new(&format!("{RULE}/{field}"))) else {
        return Ok(());
    };
    for word in term.flags() {
        let mut fields = kind.fields.iter();
        if !fields.any(|field| *field.tmsh == *word.as_str() && field.form == Form::Flag) {
            return Err(format!("the catalogue has no word {word}"));
        }
    }
    Ok(())
}

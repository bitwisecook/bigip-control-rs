// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The rules of an LTM policy. A rule is an entry of its policy, and its
//! conditions and its actions are two fields with the text of
//! [`policy_text`]. A change writes the whole list, because the device names
//! each condition and action by its place.

use bigip_call::{Class, Problem};
use bigip_conf_tree::{objects::quote, tmsh};
use bigip_object::{Field, Form, Input, Kind, KindSchema, ObjectRef, Schema, Value};
use bigip_planner::Change;
use bigip_planner::policy_text::{self, ACTIONS, CONDITIONS, RULE, Term};
use serde_json::{Map, Value as Json, json};

pub(crate) const STRATEGY: &str = "strategy";

const FIELDS: [&str; 2] = [CONDITIONS, ACTIONS];

pub(crate) fn is_policy(kind: &Kind) -> bool {
    kind.path() == "ltm/policy"
}

/// The rule with its two lists as text. The catalogue has each of them only as a
/// kind.
pub(crate) fn kind(catalogue: &Schema) -> KindSchema {
    let rule = catalogue.get(&Kind::new(RULE)).cloned();
    let mut rule = rule.unwrap_or_else(|| KindSchema::new(RULE));
    // tmsh leaves the ordinal 0 out.
    for field in &mut rule.fields {
        if &*field.name == "ordinal" {
            field.omitted = Some("0".into());
        }
    }
    FIELDS.into_iter().fold(rule, |rule, field| {
        rule.field(Field::new(field, Form::Text))
    })
}

/// Whether the text of the field stays as tmsh writes it until [`from_tmsh`].
pub(crate) fn is_raw(kind: &Kind, field: &str) -> bool {
    policy_text::is_policy_text(kind, field)
}

/// The kind of one condition or action.
fn item_kind(field: &str) -> Kind {
    Kind::new(&format!("{RULE}/{field}"))
}

/// Gives a rule its conditions and actions. A field that the read did not show, or
/// that this codec cannot write again, stays unread.
fn put(rule: &mut Input, field: &str, terms: Option<Vec<Term>>) {
    rule.words.remove(field);
    match terms {
        Some(terms) if terms.is_empty() => {}
        Some(terms) => {
            let text = policy_text::text(&terms);
            if policy_text::parse(field, &text).is_ok_and(|again| again == terms) {
                rule.words.insert(field.into(), text.into());
            } else {
                rule.not_given.insert(field.into());
            }
        }
        None => {
            rule.not_given.insert(field.into());
        }
    }
}

/// Reads the conditions and the actions from the REST reply of a rule. A rule
/// without conditions has no reference to them in an expanded reply.
pub(crate) fn from_rest(rule: &mut Input, reply: &Json) {
    for field in FIELDS {
        let native = format!("{field}Reference");
        rule.lists.remove(native.as_str());
        rule.words.remove(native.as_str());
        let mut items = match (&reply[&native]["items"], &reply[&native]) {
            (Json::Array(items), _) => items.clone(),
            (_, Json::Null) => vec![],
            _ => {
                put(rule, field, None);
                continue;
            }
        };
        items.sort_by_key(|item| {
            item["name"]
                .as_str()
                .and_then(|name| name.parse::<u32>().ok())
        });
        let terms: Vec<_> = items.iter().map(|item| from_item(field, item)).collect();
        for (item, term) in items.iter().zip(&terms) {
            if let (Some(name), Some(term)) = (item["name"].as_str(), term) {
                rule.parts.push(part(field, name, term, true));
            }
        }
        put(rule, field, terms.into_iter().collect());
    }
}

fn from_item(field: &str, item: &Json) -> Option<Term> {
    let mut term = Term::default();
    for (name, value) in item.as_object()? {
        if matches!(
            name.as_str(),
            "kind" | "name" | "fullPath" | "generation" | "selfLink"
        ) || name.ends_with("Reference")
        {
            continue;
        }
        let word = tmsh_word(field, name);
        let text = |value: &Json| match value {
            Json::String(text) => Some(text.clone()),
            Json::Number(number) => Some(number.to_string()),
            _ => None,
        };
        match value {
            Json::Bool(true) => term.flag(&word),
            Json::Bool(false) => {}
            Json::Array(values) => {
                term.set(&word, values.iter().map(text).collect::<Option<_>>()?);
            }
            value => term.set(&word, vec![text(value)?]),
        }
    }
    term.type_first();
    Some(term)
}

/// Reads the conditions and the actions from the blocks of tmsh.
pub(crate) fn from_tmsh(rule: &mut Input, folder: &str) {
    if rule.kind.path() != RULE {
        return;
    }
    for field in FIELDS {
        let Some(text) = rule.words.get(field) else {
            continue;
        };
        let terms = blocks(field, text, folder);
        for (name, term, shows_all) in terms.iter().flatten() {
            rule.parts.push(part(field, name, term, *shows_all));
        }
        put(
            rule,
            field,
            terms.map(|all| all.into_iter().map(|(_, term, _)| term).collect()),
        );
    }
}

fn blocks(field: &str, text: &str, folder: &str) -> Option<Vec<(String, Term, bool)>> {
    if text.trim() == "none" {
        return Some(vec![]);
    }
    let inside = text.trim().strip_prefix('{')?.strip_suffix('}')?;
    let (blocks, complete) = tmsh::stanzas(inside);
    if !complete {
        return None;
    }
    let mut all = blocks
        .iter()
        .map(|block| {
            let term = policy_text::term(field, &block.body).ok()?;
            // Only a list of all properties shows the words that are not set.
            let shows_all = term.settings().contains_key("app-service");
            Some((
                block.header.trim().to_owned(),
                settled(&term, folder),
                shows_all,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    all.sort_by_key(|(name, ..)| name.parse::<u32>().ok());
    Some(all)
}

/// The words without those that are not set, and with the full name of each object.
fn settled(term: &Term, folder: &str) -> Term {
    let mut out = Term::default();
    term.flags().iter().for_each(|flag| out.flag(flag));
    term.implied().for_each(|flag| out.flag(flag));
    for (word, values) in term.settings() {
        if *values == ["none"] {
            continue;
        }
        let mut values = values.clone();
        if !policy_text::object_kinds(word).is_empty() && !values[0].starts_with('/') {
            let folder = match folder.trim_end_matches('/') {
                "" if !values[0].contains('/') => "/Common",
                folder => folder,
            };
            values[0] = format!("{folder}/{}", values[0]);
        }
        out.set(word, values);
    }
    out
}

/// One condition or action as a part of its rule, for a read with types and
/// links. The text of the rule has all of it, and is what a change writes. A
/// saved file leaves out the words that BIG-IP adds by itself.
fn part(field: &str, name: &str, term: &Term, shows_all: bool) -> Input {
    let kind = item_kind(field);
    let known = crate::schema().get(&kind);
    let mut part = Input::new(kind.clone(), name);
    let flags = term.flags().iter().map(|flag| flag.as_str().into());
    let flags: Vec<Box<str>> = flags.chain(term.implied().map(Into::into)).collect();
    for flag in flags {
        part.words.insert(flag, "true".into());
    }
    for (word, values) in term.settings() {
        let word = if word == "name" { "tm-name" } else { word };
        let field = known.and_then(|known| known.get(word));
        if field.is_some_and(|field| matches!(field.form, Form::List(_))) {
            let values = values.iter().map(|value| value.as_str().into());
            part.lists.insert(word.into(), values.collect());
        } else {
            part.words.insert(word.into(), values.join(" ").into());
        }
    }
    if !shows_all {
        let fields = known.into_iter().flat_map(|known| &known.fields);
        let added = fields.filter(|field| policy_text::is_implied(&field.name));
        let missing = added.filter(|field| !part.words.contains_key(&*field.name));
        part.not_given = missing.map(|field| (*field.name).into()).collect();
    }
    part
}

/// The property of a word. The property `name` is the place of the item.
fn rest_word(field: &str, word: &str) -> String {
    if word == "name" {
        return "tmName".into();
    }
    let known = crate::schema().get(&item_kind(field));
    let known = known.and_then(|known| known.fields.iter().find(|one| &*one.tmsh == word));
    known.map_or_else(|| camel(word), |field| field.rest.to_string())
}

fn tmsh_word(field: &str, name: &str) -> String {
    if name == "tmName" {
        return "name".into();
    }
    let known = crate::schema().get(&item_kind(field));
    let known = known.and_then(|known| known.fields.iter().find(|one| &*one.rest == name));
    if let Some(known) = known {
        return known.tmsh.to_string();
    }
    name.chars()
        .flat_map(|c| {
            let dash = c.is_ascii_uppercase().then_some('-');
            dash.into_iter().chain([c.to_ascii_lowercase()])
        })
        .collect()
}

fn camel(word: &str) -> String {
    let mut parts = word.split('-');
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |name, part| {
        let (head, rest) = part.split_at(part.len().min(1));
        name + &head.to_ascii_uppercase() + rest
    })
}

/// The conditions or the actions that a change writes, or `None` for another field.
fn terms(
    kind: &Kind,
    key: &ObjectRef,
    field: &str,
    change: &Change,
) -> Option<Result<Vec<Term>, Problem>> {
    if !policy_text::is_policy_text(kind, field) {
        return None;
    }
    let refuse = |why: String| {
        Problem::new(
            Class::Invalid,
            "bigip.units.field",
            format!("{key} {why}: give one line for each of the {field}, in the words of tmsh"),
        )
        .target(key.to_string())
    };
    Some(match change {
        Change::Clear => Ok(vec![]),
        Change::Set(Value::Text(text)) => policy_text::parse(field, text)
            .and_then(|terms| {
                terms.iter().try_for_each(check)?;
                Ok(terms)
            })
            .map_err(refuse),
        _ => Err(refuse(format!("{field} takes text"))),
    })
}

/// Refuses a value that one of the two drivers cannot give back.
fn check(term: &Term) -> Result<(), String> {
    for (word, values) in term.settings() {
        if values.iter().any(|value| value == "none") {
            return Err(format!(
                "{word} is none, which tmsh shows for a word that is not set, so leave {word} out"
            ));
        }
        if !policy_text::object_kinds(word).is_empty() && !values[0].starts_with('/') {
            return Err(format!("{word} {} needs its full path", values[0]));
        }
    }
    Ok(())
}

/// The property and the list of a change, or `None` for another field.
pub(crate) fn rest_property(
    kind: &Kind,
    key: &ObjectRef,
    field: &str,
    change: &Change,
) -> Option<Result<(String, Json), Problem>> {
    let terms = terms(kind, key, field, change)?;
    Some(terms.map(|terms| {
        let items = terms.iter().enumerate().map(|(place, term)| {
            let mut item = Map::from_iter([("name".to_owned(), json!(place.to_string()))]);
            for flag in term.flags() {
                item.insert(rest_word(field, flag), json!(true));
            }
            for (word, values) in term.settings() {
                let value = match values.first().map(|value| value.parse::<u32>()) {
                    Some(Ok(number)) if policy_text::is_number(word) => json!(number),
                    _ if word == "values" => json!(values),
                    _ => json!(values[0]),
                };
                item.insert(rest_word(field, word), value);
            }
            Json::Object(item)
        });
        (field.to_owned(), items.collect())
    }))
}

/// The tmsh setting of a change, or `None` for another field.
pub(crate) fn tmsh_setting(
    kind: &Kind,
    key: &ObjectRef,
    field: &str,
    change: &Change,
    new: bool,
) -> Option<Result<String, Problem>> {
    let terms = terms(kind, key, field, change)?;
    Some(terms.map(|terms| {
        if terms.is_empty() {
            return format!("{field} none");
        }
        let items: Vec<_> = terms
            .iter()
            .enumerate()
            .map(|(place, term)| {
                let mut words = term.flags().to_vec();
                for (word, values) in term.settings() {
                    let values: Vec<_> = values.iter().map(|value| quote(value)).collect();
                    words.push(if word == "values" {
                        format!("{word} {{ {} }}", values.join(" "))
                    } else {
                        format!("{word} {}", values.join(" "))
                    });
                }
                format!("{place} {{ {} }}", words.join(" "))
            })
            .collect();
        let verb = if new { "add" } else { "replace-all-with" };
        format!("{field} {verb} {{ {} }}", items.join(" "))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REST: &str = include_str!("../../tests/data/ltm-policy-rules.json");
    const TMSH: &str = include_str!("../../tests/data/ltm-policy.tmsh");
    const SAVED: &str = include_str!("../../tests/data/ltm-policy.conf");

    fn text_of(input: &Input, rule: &str, field: &str) -> Option<String> {
        let mut parts = input.parts.iter();
        let rule = parts.find(|part| part.name.as_deref() == Some(rule))?;
        assert!(!rule.not_given.contains(field), "{rule:?} {field}");
        rule.words.get(field).map(ToString::to_string)
    }

    fn tmsh(text: &str) -> Input {
        batch(text).inputs.remove(0).input
    }

    fn batch(text: &str) -> crate::Batch {
        let plan = crate::ReadPlan {
            kinds: [Kind::new("ltm/policy")].into(),
            ..Default::default()
        };
        let file = crate::codec::tmsh::TextFile {
            text,
            folder: "/",
            path: None,
        };
        crate::codec::tmsh::read_files(&[file], &plan, "test")
    }

    /// The three forms are of one policy of BIG-IP 21.1.0.4.
    #[test]
    fn each_source_gives_the_same_rules() {
        let reply: Json = serde_json::from_str(REST).unwrap();
        let rest = crate::codec::rest::native(&Kind::new("ltm/policy"), &reply).unwrap();
        for input in [&rest.input, &tmsh(TMSH), &tmsh(SAVED)] {
            for (rule, conditions, actions) in [
                (
                    "first",
                    Some(
                        "http-host host values { shop.example.com }\nhttp-uri path starts-with values { /cart /checkout }",
                    ),
                    "forward select pool /P/shop_pool\nhttp-header insert name X-Shop value yes\nasm enable policy /P/waf",
                ),
                (
                    "second",
                    Some("http-host host not values { shop.example.com }"),
                    "http-reply redirect location https://www.example.com/\nasm disable",
                ),
                ("third", None, "asm disable"),
            ] {
                let same = |field: &str, want: Option<&str>| {
                    let got = text_of(input, rule, field);
                    let equal = match (&got, want) {
                        (Some(got), Some(want)) => policy_text::same(field, got, want),
                        (got, want) => got.as_deref() == want,
                    };
                    assert!(equal, "{rule} {field}: {got:?}");
                };
                same(CONDITIONS, conditions);
                same(ACTIONS, Some(actions));
            }
            let first = input
                .parts
                .iter()
                .find(|p| p.name.as_deref() == Some("first"));
            let kind = item_kind(ACTIONS);
            let parts = first.unwrap().parts.iter();
            let actions: Vec<_> = parts.filter(|part| part.kind == kind).collect();
            assert_eq!(actions.len(), 3);
            assert_eq!(&*actions[2].words["policy"], "/P/waf");
        }
    }

    /// The parts have what the text has, with types. Each link of an action leads
    /// back to the rule.
    #[test]
    fn each_source_gives_the_same_conditions_and_actions() {
        use crate::port::{baseline_digest, content_digest, scope_digest};
        use bigip_object::{FieldState, Value};
        let mut text = TMSH.to_owned() + "\nltm pool /P/shop_pool { }\n";
        let kinds = [Kind::new("ltm/policy"), Kind::new("ltm/pool")];
        let read = |text: &str| {
            let plan = crate::ReadPlan {
                kinds: kinds.clone().into(),
                ..Default::default()
            };
            crate::codec::tmsh::read_text(text, "/", &plan, "test")
        };
        let mut rest = read("ltm pool /P/shop_pool { }\n");
        let reply: Json = serde_json::from_str(REST).unwrap();
        rest.inputs
            .push(crate::codec::rest::native(&kinds[0], &reply).unwrap());
        let key = ObjectRef::new("ltm/policy", "/P/shop");
        let wanted = crate::Read::keys([key.clone(), ObjectRef::new("ltm/pool", "/P/shop_pool")]);
        let live = read(&text);
        text = SAVED.to_owned() + "\nltm pool /P/shop_pool { }\n";
        let views =
            [rest, live, read(&text)].map(|batch| crate::assemble("east", batch, &wanted).unwrap());
        let first = |view: &crate::View| {
            view.observation(&key)
                .unwrap()
                .parts
                .values()
                .next()
                .unwrap()
                .clone()
        };
        let [rest, live, saved] = views.each_ref().map(first);
        assert_eq!(rest.parts.len(), 5);
        for (name, entry) in &rest.parts {
            assert_eq!(entry.fields, live.parts[name].fields, "{name}");
            for (field, state) in &saved.parts[name].fields {
                if policy_text::is_implied(field) {
                    assert!(matches!(state, FieldState::Unread(_)), "{name} {field}");
                } else {
                    assert_eq!(*state, entry.fields[field], "{name} {field}");
                }
            }
        }
        let known = |place: &str, field: &str| {
            let found = rest
                .parts
                .values()
                .find(|part| part.key.to_string().ends_with(place));
            found.unwrap().fields[field].value().cloned()
        };
        let words = ["/cart", "/checkout"].map(Value::from).to_vec();
        assert_eq!(known("conditions 1", "values"), Some(Value::List(words)));
        assert_eq!(
            known("conditions 1", "starts-with"),
            Some(Value::Flag(true))
        );
        assert_eq!(known("actions 0", "pool"), Some("/P/shop_pool".into()));
        assert_eq!(known("actions 0", "port"), Some(0.into()));
        for view in &views {
            let pool = view.of_kind(&kinds[1]).next().unwrap();
            let mut users = pool.used_by();
            assert!(users.any(|user| user.field == "pool" && user.object.name() == Some("0")));

            // The text of the rule has the entries, so they change no digest.
            let whole = view.observation(&key).unwrap();
            let mut text_only = whole.clone();
            for rule in text_only.parts.values_mut() {
                rule.parts.clear();
            }
            assert_eq!(baseline_digest(whole), baseline_digest(&text_only));
            assert_eq!(content_digest(whole), content_digest(&text_only));
            assert_eq!(scope_digest(Some(whole)), scope_digest(Some(&text_only)));
        }
    }

    /// A delete of the policy and its rules has an inverse with all that a create
    /// needs, and nothing that the device sets.
    #[test]
    fn a_deleted_policy_can_come_back() {
        use bigip_planner::{Edit, plan_with};
        let reply: Json = serde_json::from_str(REST).unwrap();
        let mut rest = batch(TMSH);
        rest.inputs = vec![crate::codec::rest::native(&Kind::new("ltm/policy"), &reply).unwrap()];
        for batch in [rest, batch(TMSH)] {
            let key = ObjectRef::new("ltm/policy", "/P/shop");
            let read = crate::Read::key(key.clone());
            let view = crate::assemble("east", batch, &read).unwrap();
            let seen = [(key.clone(), view.observation(&key).unwrap().clone())].into();
            let rules = ["first", "second", "third"].map(|name| key.clone().part(RULE, name));
            let mut edits: Vec<_> = rules.map(|key| Edit::Delete { key }).into();
            edits.push(Edit::Delete { key });
            let plan = plan_with(&seen, &edits, Some(crate::schema()));
            assert_eq!((plan.blockers, plan.irreversible), (vec![], vec![]));
            let [first, .., policy] = &plan.operations[..] else {
                panic!("four deletes")
            };
            let fields = |change: &Change| match change {
                Change::Create(fields) => fields.keys().map(ToString::to_string).collect(),
                other => vec![format!("{other:?}")],
            };
            assert_eq!(fields(&policy.inverse), ["strategy"]);
            assert_eq!(fields(&first.inverse), ["actions", "conditions", "ordinal"]);
        }
    }

    #[test]
    fn a_change_writes_the_list_that_the_device_gives() {
        let key = ObjectRef::new("ltm/policy", "/P/shop").part(RULE, "first");
        let reply: Json = serde_json::from_str(REST).unwrap();
        let item = &reply["rulesReference"]["items"][0];
        for field in FIELDS {
            let mut rule = Input::new(Kind::new(RULE), "first");
            from_rest(&mut rule, item);
            let change = Change::Set(Value::Text(rule.words[field].clone()));
            let (name, list) = rest_property(&key.kind, &key, field, &change)
                .unwrap()
                .unwrap();
            assert_eq!(name, field);
            for (sent, kept) in list.as_array().unwrap().iter().zip(
                item[format!("{field}Reference")]["items"]
                    .as_array()
                    .unwrap(),
            ) {
                for (word, value) in sent.as_object().unwrap() {
                    assert_eq!(&kept[word], value, "{word}");
                }
            }
        }
        let change = Change::Set("http-header insert name X-A value \"a b\"\nasm disable".into());
        for (new, verb) in [(true, "add"), (false, "replace-all-with")] {
            let text = tmsh_setting(&key.kind, &key, ACTIONS, &change, new).unwrap();
            assert_eq!(
                text.unwrap(),
                format!(
                    "actions {verb} {{ 0 {{ http-header insert name X-A value \"a b\" }} 1 {{ asm disable }} }}"
                )
            );
        }
        let clear = tmsh_setting(&key.kind, &key, CONDITIONS, &Change::Clear, false).unwrap();
        assert_eq!(clear.unwrap(), "conditions none");
    }

    #[test]
    fn a_write_needs_values_that_each_driver_gives_back() {
        let key = ObjectRef::new("ltm/policy", "/P/lp").part(RULE, "r");
        for (line, why) in [
            ("forward select pool web", "needs its full path"),
            ("http-header insert name X value none", "leave value out"),
            ("forward Pool /P/web", "not a word of tmsh"),
        ] {
            let change = Change::Set(line.into());
            let problem = rest_property(&key.kind, &key, ACTIONS, &change)
                .unwrap()
                .unwrap_err();
            assert!(problem.message.contains(why), "{problem}");
        }
    }

    /// A list that the reply does not contain is not an empty list.
    #[test]
    fn a_reply_without_the_items_leaves_the_field_unread() {
        let mut rule = Input::new(Kind::new(RULE), "r");
        let reply =
            json!({"actionsReference": {"link": "https://localhost/x", "isSubcollection": true}});
        from_rest(&mut rule, &reply);
        assert!(rule.not_given.contains(ACTIONS));
        assert!(!rule.not_given.contains(CONDITIONS));
    }

    /// Each word of the catalogue that takes a value is in the list of the planner.
    #[test]
    fn the_catalogue_and_the_planner_agree_on_the_words() {
        for field in FIELDS {
            let kind = item_kind(field);
            let known = crate::schema().get(&kind).unwrap();
            // Only the REST reference has these names, and they are no words of tmsh.
            let words = known.fields.iter().filter(|f| !f.name.ends_with("_spec"));
            for known in words {
                let word = if &*known.name == "tm-name" {
                    "name"
                } else {
                    &known.tmsh
                };
                let flag = known.form == bigip_object::Form::Flag;
                assert_eq!(
                    policy_text::takes_value(field, word),
                    !flag,
                    "{field} {word}"
                );
            }
        }
    }
}

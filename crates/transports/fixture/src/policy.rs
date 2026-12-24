// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The rules of an LTM policy, in REST and in tmsh. The device replaces a whole
//! list of actions or conditions, and gives a rule without an ordinal 0.

use std::fmt::Write as _;
use std::iter::Peekable;

use bigip_conf_tree::objects::quote;
use serde_json::{Map, Value, json};

use crate::State;
use crate::traffic::{rest_name, tmsh_name};

type Refusal = (u16, String);

const LISTS: [&str; 2] = ["actions", "conditions"];
/// The words that have a value, of those that the tests use.
const VALUED: [&str; 8] = [
    "datagroup",
    "location",
    "name",
    "policy",
    "pool",
    "port",
    "value",
    "status",
];

/// The rules of a create or of the reply of the same policy.
pub(crate) fn rules(body: &Value) -> Value {
    let given = body["rules"].as_array().map_or(&[][..], Vec::as_slice);
    let rules: Vec<_> = given.iter().map(|rule| written(&json!({}), rule)).collect();
    json!({"isSubcollection": true, "items": rules})
}

/// The words that the device derives from the actions of the rules.
pub(crate) fn controls(rules: &Value) -> Vec<&'static str> {
    let rules = rules["items"].as_array().into_iter().flatten();
    let actions: Vec<&Value> = rules
        .filter_map(|rule| rule["actionsReference"]["items"].as_array())
        .flatten()
        .collect();
    [("forward", "forwarding"), ("asm", "asm")]
        .into_iter()
        .filter(|(word, _)| actions.iter().any(|action| action[*word] == true))
        .map(|(_, control)| control)
        .collect()
}

/// The profiles that the device derives from the rules: a forward action needs the
/// HTTP profile too, and a `tcp` condition needs both.
pub(crate) fn requires(rules: &Value) -> Vec<&'static str> {
    let rules = rules["items"].as_array().into_iter().flatten();
    let words: Vec<&String> = rules
        .flat_map(|rule| ["actionsReference", "conditionsReference"].map(|list| &rule[list]))
        .filter_map(|list| list["items"].as_array())
        .flatten()
        .filter_map(Value::as_object)
        .flat_map(|item| item.iter().filter(|(_, value)| **value == true))
        .map(|(word, _)| word)
        .collect();
    let tcp = words.iter().any(|word| *word == "tcp");
    let http = tcp
        || words
            .iter()
            .any(|word| *word == "forward" || word.starts_with("http"));
    [(http, "http"), (tcp, "tcp")]
        .into_iter()
        .filter_map(|(needed, word)| needed.then_some(word))
        .collect()
}

/// What the device does at the commit for each virtual server with an LTM policy
/// that enables a WAF policy: it needs the web security profile, and the profile
/// `ASM_<policy>` comes and goes with the WAF policy.
pub(crate) fn settle_waf(state: &mut State) -> Result<(), String> {
    for (server, profiles) in &mut state.virtuals {
        let Some(fields) = state.virtual_fields.get(server) else {
            continue;
        };
        let Some(attached) = fields.get("policiesReference") else {
            continue;
        };
        let attached = attached["items"].as_array().into_iter().flatten();
        let mut own = Vec::new();
        for name in attached.filter_map(|item| item["fullPath"].as_str()) {
            let Some(policy) = state.ltm_policies.get(name) else {
                continue;
            };
            let rules = &policy["rulesReference"];
            if !controls(rules).contains(&"asm") {
                continue;
            }
            if !profiles.iter().any(|one| one == "/Common/websecurity") {
                return Err(format!(
                    "010716d9:3: Virtual server {server} requires a profile of type websecurity for ltm policy {name}"
                ));
            }
            let rules = rules["items"].as_array().into_iter().flatten();
            let actions = rules
                .filter_map(|rule| rule["actionsReference"]["items"].as_array())
                .flatten();
            for waf in actions.filter_map(|action| action["policy"].as_str()) {
                let (folder, short) = waf.rsplit_once('/').unwrap_or(("/Common", waf));
                let profile = format!("{folder}/ASM_{short}");
                if !own.contains(&profile) {
                    own.push(profile);
                }
            }
        }
        profiles.retain(|one| !one.contains("/ASM_"));
        profiles.extend(own);
    }
    Ok(())
}

/// A rule after a write of these properties.
fn written(before: &Value, body: &Value) -> Value {
    let mut rule = before.clone();
    for (name, value) in body.as_object().into_iter().flatten() {
        if !LISTS.contains(&name.as_str()) {
            rule[name] = value.clone();
            continue;
        }
        let reference = format!("{name}Reference");
        match value.as_array() {
            Some(items) if !items.is_empty() => {
                rule[&reference] = json!({"isSubcollection": true, "items": items});
            }
            _ => {
                rule.as_object_mut().map(|rule| rule.remove(&reference));
            }
        }
    }
    if rule["ordinal"].is_null() {
        rule["ordinal"] = json!(0);
    }
    rule
}

/// A write under `rules` of a draft.
pub(crate) fn write(
    policy: &mut Value,
    method: &str,
    tail: &[&str],
    body: &Value,
) -> Result<(), Refusal> {
    let missing = |what: &str| {
        (
            404,
            format!("01020036:3: The requested {what} was not found."),
        )
    };
    let rules = policy["rulesReference"]["items"]
        .as_array_mut()
        .ok_or_else(|| missing("policy"))?;
    let name = tail.get(1).copied().or(body["name"].as_str());
    let at = rules.iter().position(|rule| rule["name"].as_str() == name);
    match (method, tail, at) {
        ("POST", ["rules"], None) => rules.push(written(&json!({}), body)),
        ("POST", ["rules"], Some(_)) => {
            return Err((409, "01020066:3: The requested rule already exists.".into()));
        }
        ("PATCH", ["rules", _], Some(at)) => rules[at] = written(&rules[at], body),
        ("DELETE", ["rules", _], Some(at)) => {
            rules.remove(at);
        }
        ("PATCH", ["rules", _, "actions", action], Some(at)) => {
            let actions = rules[at]["actionsReference"]["items"].as_array_mut();
            let found = actions.and_then(|all| all.iter_mut().find(|one| one["name"] == *action));
            let found = found.ok_or_else(|| missing("action"))?;
            for (field, value) in body.as_object().into_iter().flatten() {
                found[field] = value.clone();
            }
        }
        (_, ["rules", ..], None) => return Err(missing("rule")),
        _ => return Err((400, format!("unsupported {method} {tail:?}"))),
    }
    Ok(())
}

/// One tmsh line as the requests that REST has for it: the method, the rest of
/// the path after the policy, and the body.
pub(crate) fn requests(words: &[&str]) -> Option<Vec<(&'static str, String, Value)>> {
    match words {
        ["publish", _, _, name] => Some(vec![(
            "POST",
            String::new(),
            json!({"command": "publish", "name": name}),
        )]),
        ["delete", ..] => Some(vec![("DELETE", String::new(), json!({}))]),
        ["modify", _, _, _, "create-draft"] => {
            Some(vec![("PATCH", "?options=create-draft".into(), json!({}))])
        }
        ["modify", _, _, _, "rules", "delete", rest @ ..] => {
            let names = rest.iter().filter(|word| !matches!(**word, "{" | "}"));
            Some(
                names
                    .map(|name| ("DELETE", format!("/rules/{name}"), json!({})))
                    .collect(),
            )
        }
        ["modify", _, _, _, "rules", verb, "{", rest @ ..] => {
            let all = entries(&mut rest.iter().copied().peekable()).into_iter();
            Some(
                all.map(|rule| {
                    if *verb == "add" {
                        return ("POST", "/rules".to_owned(), rule);
                    }
                    let name = rule["name"].as_str().unwrap_or_default();
                    ("PATCH", format!("/rules/{name}"), rule)
                })
                .collect(),
            )
        }
        [verb, _, _, _, "{", rest @ ..] => {
            let body = settings(&mut rest.iter().copied().peekable(), false);
            let method = if *verb == "create" { "POST" } else { "PATCH" };
            Some(vec![(method, String::new(), Value::Object(body))])
        }
        _ => None,
    }
}

fn entries<'w>(words: &mut Peekable<impl Iterator<Item = &'w str>>) -> Vec<Value> {
    let mut all = Vec::new();
    while let Some(name) = words.next().filter(|word| *word != "}") {
        words.next_if_eq(&"{");
        let place = name.bytes().all(|byte| byte.is_ascii_digit());
        let mut entry = settings(words, place);
        if let Some(name) = entry.remove("name") {
            entry.insert("tmName".into(), name);
        }
        entry.insert("name".into(), json!(name));
        all.push(Value::Object(entry));
    }
    all
}

/// The settings of a block, to its end. In an item, a word can stand alone.
fn settings<'w>(
    words: &mut Peekable<impl Iterator<Item = &'w str>>,
    item: bool,
) -> Map<String, Value> {
    let mut all = Map::new();
    while let Some(word) = words.next().filter(|word| *word != "}") {
        let value = if word == "values" {
            words.next_if_eq(&"{");
            words.by_ref().take_while(|word| *word != "}").collect()
        } else if matches!(word, "rules" | "actions" | "conditions") {
            if words.next() == Some("none") {
                json!([])
            } else {
                words.next_if_eq(&"{");
                Value::Array(entries(words))
            }
        } else if item && !VALUED.contains(&word) {
            json!(true)
        } else {
            let value = words.next().unwrap_or_default();
            value
                .parse::<i64>()
                .map_or_else(|_| json!(value), |number| json!(number))
        };
        all.insert(rest_name(word), value);
    }
    all
}

/// The text of `list ltm policy NAME`.
pub(crate) fn listing(name: &str, policy: &Value) -> String {
    let mut text = format!("ltm policy {name} {{\n");
    for field in ["description", "status", "strategy"] {
        if let Some(value) = policy[field].as_str() {
            // tmsh leaves out the folder that it is in.
            let value = value.strip_prefix("/Common/").unwrap_or(value);
            let _ = writeln!(text, "    {field} {}", quote(value));
        }
    }
    for field in ["controls", "requires"] {
        let words = policy[field].as_array().into_iter().flatten();
        let words: Vec<_> = words.filter_map(Value::as_str).collect();
        if !words.is_empty() {
            let _ = writeln!(text, "    {field} {{ {} }}", words.join(" "));
        }
    }
    text.push_str("    draft-copy none\n    published-copy none\n");
    text.push_str("    references {\n        acl-rules none\n        ce-profiles none\n        virtual-servers none\n    }\n");
    let items = |value: &Value| value["items"].as_array().cloned().unwrap_or_default();
    let rules = items(&policy["rulesReference"]);
    if rules.is_empty() {
        text.push_str("    rules none\n}\n");
        return text;
    }
    text.push_str("    rules {\n");
    for rule in rules {
        let _ = writeln!(
            text,
            "        {} {{",
            rule["name"].as_str().unwrap_or_default()
        );
        for list in LISTS {
            let all = items(&rule[format!("{list}Reference")]);
            if all.is_empty() {
                let _ = writeln!(text, "            {list} none");
                continue;
            }
            let _ = writeln!(text, "            {list} {{");
            for item in all {
                let _ = writeln!(
                    text,
                    "                {} {{",
                    item["name"].as_str().unwrap_or_default()
                );
                for (word, value) in item.as_object().into_iter().flatten() {
                    let word = match word.as_str() {
                        "name" | "generation" => continue,
                        "tmName" => "name".to_owned(),
                        word => tmsh_name(word),
                    };
                    let value = match value {
                        Value::Bool(_) => String::new(),
                        Value::Array(all) => {
                            let all = all.iter().filter_map(Value::as_str).map(quote);
                            format!(" {{ {} }}", all.collect::<Vec<_>>().join(" "))
                        }
                        Value::String(text) => format!(" {}", quote(text)),
                        value => format!(" {value}"),
                    };
                    let _ = writeln!(text, "                    {word}{value}");
                }
                text.push_str("                }\n");
            }
            text.push_str("            }\n");
        }
        // The device leaves the ordinal 0 out.
        if rule["ordinal"] != 0 {
            let _ = writeln!(text, "            ordinal {}", rule["ordinal"]);
        }
        text.push_str("        }\n");
    }
    text.push_str("    }\n}\n");
    text
}

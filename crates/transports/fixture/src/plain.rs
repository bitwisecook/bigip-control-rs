// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The options of client SSL profiles, nodes, iRules, cipher rules, cipher
//! groups and tmsh scripts, in the forms of tmsh and REST that 21.1.0.4 gives.
//! The options of server SSL profiles are a part of those in the reference of F5.

use std::fmt::Write as _;

use bigip_conf_tree::objects::quote;
use serde_json::{Map, Value, json};

use crate::gtm::{self, Objects};

/// The options of each kind, one on a line: the name in tmsh, the name in REST
/// and the value of a new object. A number is a number in REST, and one after
/// `'` is a string there. `-` is `none` in tmsh, and REST leaves the option out.
/// `fqdn.name` is an option of the block `fqdn`.
const OPTIONS: [(&str, &str); 10] = [
    (
        "ltm/profile/http",
        "defaults-from defaultsFrom -\n\
         hsts.include-subdomains hsts.includeSubdomains enabled\n\
         hsts.maximum-age hsts.maximumAge 16070400\nhsts.mode hsts.mode disabled\n\
         hsts.preload hsts.preload disabled",
    ),
    (
        "ltm/profile/client-ssl",
        include_str!("options/client-ssl.txt"),
    ),
    (
        "ltm/profile/server-ssl",
        include_str!("options/server-ssl.txt"),
    ),
    (
        "ltm/node",
        "address address -\nconnection-limit connectionLimit 0\ndelay-timeout delayTimeout 0\n\
         description description -\ndynamic-ratio dynamicRatio 1\nephemeral ephemeral false\n\
         fqdn.address-family fqdn.addressFamily ipv4\nfqdn.autopopulate fqdn.autopopulate disabled\n\
         fqdn.down-interval fqdn.downInterval 5\nfqdn.interval fqdn.interval '3600\nfqdn.name fqdn.tmName -\n\
         logging logging disabled\nmonitor monitor default\nrate-limit rateLimit disabled\n\
         ratio ratio 1\nsession session user-enabled\nstate state unchecked\n",
    ),
    (
        "ltm/auth/radius-server",
        "description description -\nport port 1812\nsecret secret -\nserver server -\n\
         timeout timeout 3\n",
    ),
    ("net/port-list", "description description -\n"),
    ("ltm/rule", "ignore-verification ignoreVerification -\n"),
    (
        "ltm/cipher/rule",
        "cipher cipher -\ndescription description -\ndh-groups dhGroups -\n\
         signature-algorithms signatureAlgorithms -\n",
    ),
    (
        "ltm/cipher/group",
        "allow allow -\ndescription description -\nexclude exclude -\n\
         ordering ordering default\nrequire require -\n",
    ),
    (
        "cli/script",
        "description description -\nignore-verification ignoreVerification false\n\
         total-signing-status totalSigningStatus not-all-signed\n\
         verification-status verificationStatus none\n",
    ),
];

/// The object that holds an option, and the name of the option there.
fn place<'v>(
    object: &'v mut Map<String, Value>,
    rest: &str,
) -> (&'v mut Map<String, Value>, String) {
    match rest.split_once('.') {
        Some((block, name)) => {
            let block = object.entry(block).or_insert_with(|| json!({}));
            (
                block.as_object_mut().expect("a block is an object"),
                name.into(),
            )
        }
        None => (object, rest.into()),
    }
}

/// The value of an option.
fn value<'v>(object: &'v Value, rest: &str) -> Option<&'v Value> {
    match rest.split_once('.') {
        Some((block, name)) => object.get(block)?.get(name),
        None => object.get(rest),
    }
}

/// Changes an object. The options that a block leaves out stay.
pub(crate) fn update(object: &mut Map<String, Value>, field: &str, new: &Value) {
    match (object.get_mut(field), new) {
        (Some(Value::Object(old)), Value::Object(new)) if matches!(field, "fqdn" | "hsts") => {
            old.extend(new.clone());
        }
        _ => {
            if matches!(field, ENTRIES | "cert" | "key" | "chain") {
                object.insert("inheritCertkeychain".into(), json!("false"));
            }
            object.insert(field.into(), new.clone());
        }
    }
}

/// The certificate entries of a client SSL profile in REST.
const ENTRIES: &str = "certKeyChain";

/// Gives the entries of a profile their other values. A profile without an own
/// one shows that of its parent. `cert`, `key` and `chain` show the RSA entry,
/// here each one that is not named `ec`. A passphrase is encrypted.
fn complete_entries(profile: &mut Map<String, Value>) {
    if !profile.contains_key(ENTRIES) {
        let parent = json!([{"name": "default", "cert": "/Common/default.crt",
            "key": "/Common/default.key"}]);
        profile.insert(ENTRIES.into(), parent);
        profile.insert("inheritCertkeychain".into(), json!("true"));
    }
    profile
        .entry("inheritCertkeychain")
        .or_insert_with(|| json!("false"));
    let entries = profile.get_mut(ENTRIES).and_then(Value::as_array_mut);
    let entries = entries.expect("the entries are a list");
    entries.sort_by_key(|entry| entry["name"].to_string());
    for entry in &mut *entries {
        for (field, value) in [
            ("appService", "none"),
            ("chain", "none"),
            ("usage", "SERVER"),
        ] {
            if entry[field].is_null() {
                entry[field] = json!(value);
            }
        }
        if entry["passphrase"].is_string() {
            entry["passphrase"] = json!("$M$fixture");
        }
    }
    let rsa = entries.iter().find(|entry| entry["name"] != "ec").cloned();
    for field in ["cert", "key", "chain"] {
        let value = rsa
            .as_ref()
            .map_or_else(|| json!("none"), |rsa| rsa[field].clone());
        profile.insert(field.into(), value);
    }
}

/// Shows the list of options as a sorted text, and ends the inheritance of the CA for a
/// new profile with a CA of its own, also with the value `none`.
fn complete_options(profile: &mut Map<String, Value>) {
    let text = match profile.get("tmOptions") {
        None => "{ dont-insert-empty-fragments no-tlsv1.3 }".to_owned(),
        Some(Value::Array(names)) => {
            let mut names: Vec<_> = names.iter().filter_map(Value::as_str).collect();
            names.sort_unstable();
            format!("{{ {} }}", names.join(" "))
        }
        Some(_) => return,
    };
    profile.insert("tmOptions".into(), json!(text));
    if profile.contains_key("proxyCaCert") {
        let inherits = profile.entry("inheritCaCertkeychain");
        inherits.or_insert_with(|| json!("false"));
    }
}

/// The text that a GET gives for the options of an SSL profile. A write takes
/// only a list.
pub(crate) fn refused_options<'b>(kind: &str, body: &'b Value) -> Option<&'b str> {
    let text = body["tmOptions"].as_str()?;
    (is_ssl(kind) && text != "none").then_some(text)
}

fn is_ssl(kind: &str) -> bool {
    matches!(kind, "ltm/profile/client-ssl" | "ltm/profile/server-ssl")
}

/// Changes the entries of a profile as `cert-key-chain VERB { NAME { … } }`.
fn change_entries(entries: &mut Vec<Value>, inherits: bool, words: &[&str]) -> Result<(), String> {
    let [verb, "{", inside @ .., "}"] = words else {
        return Err("Syntax Error: \"cert-key-chain\" unexpected argument".into());
    };
    match *verb {
        "replace-all-with" => entries.clear(),
        "add" if inherits => {
            return Err(
                "010717e1:3: cannot contain more than one set of same certificate/key type.".into(),
            );
        }
        "delete" => {
            entries.retain(|entry| !inside.iter().any(|name| entry["name"] == *name));
            return Ok(());
        }
        _ => {}
    }
    let mut inside = inside.iter();
    while let Some(name) = inside.next() {
        let settings: Vec<_> = inside
            .by_ref()
            .take_while(|word| **word != "}")
            .skip(1)
            .collect();
        let at = entries.iter().position(|entry| entry["name"] == *name);
        let at = at.unwrap_or_else(|| {
            entries.push(json!({"name": name}));
            entries.len() - 1
        });
        for pair in settings.chunks(2) {
            entries[at][*pair[0]] = json!(pair[1]);
        }
    }
    Ok(())
}

/// The block of the entries that tmsh lists.
fn list_entries(object: &Value) -> String {
    let mut out = "    cert-key-chain {\n".to_owned();
    for entry in object[ENTRIES].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "        {} {{",
            entry["name"].as_str().unwrap_or_default()
        );
        for (tmsh, rest) in [
            ("app-service", "appService"),
            ("cert", "cert"),
            ("chain", "chain"),
            ("key", "key"),
            ("passphrase", "passphrase"),
            ("usage", "usage"),
        ] {
            let _ = writeln!(
                out,
                "            {tmsh} {}",
                entry[rest].as_str().unwrap_or("none")
            );
        }
        out.push_str("        }\n");
    }
    out + "    }\n"
}

struct Choice {
    tmsh: &'static str,
    rest: &'static str,
    default: &'static str,
    is_number: bool,
}

fn options(kind: &str) -> impl Iterator<Item = Choice> {
    let text = OPTIONS.iter().find(|(known, _)| *known == kind);
    text.map_or("", |(_, text)| text)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (tmsh, rest, default) = (words.next()?, words.next()?, words.next()?);
            Some(Choice {
                tmsh,
                rest,
                default: default.trim_start_matches('\''),
                is_number: default.parse::<i64>().is_ok(),
            })
        })
}

fn rest_value(choice: &Choice, text: &str) -> Value {
    match text.parse::<i64>() {
        Ok(number) if choice.is_number => json!(number),
        _ => json!(text),
    }
}

/// The name that REST has for no monitor on a node or a pool member. tmsh has
/// it without the first `/` in the folder `/`, and `none` in `/Common`.
pub(crate) const NO_MONITOR: &str = "/Common/none";

pub(crate) fn name_no_monitor(object: &mut Map<String, Value>) {
    if let Some(monitor) = object.get_mut("monitor").filter(|text| **text == "none") {
        *monitor = json!(NO_MONITOR);
    }
}

/// Gives each option that has no value the value of a new object.
pub(crate) fn defaults(kind: &str, object: &mut Value) {
    let Some(object) = object.as_object_mut() else {
        return;
    };
    if kind == "ltm/profile/client-ssl" {
        complete_entries(object);
    }
    if is_ssl(kind) {
        complete_options(object);
    }
    if kind.starts_with("ltm/profile/") {
        object.entry("appService").or_insert_with(|| json!("none"));
    }
    for choice in options(kind) {
        let (object, name) = place(object, choice.rest);
        // An iRule shows only `ignore-verification true`.
        let is_none = object
            .get(&name)
            .is_none_or(|v| v == "none" || kind == "ltm/rule" && v == "false");
        if choice.default != "-" && !object.contains_key(&name) {
            let value = rest_value(&choice, choice.default);
            object.insert(name, value);
        } else if choice.default == "-" && is_none {
            object.remove(&name);
        }
    }
    // BIG-IP takes `none` for a DNS pool, and keeps `default`.
    if kind == "gtm/pool/a"
        && object
            .get("monitor")
            .is_none_or(|v| v.is_null() || v == "none")
    {
        object.insert("monitor".into(), json!("default"));
    }
    if kind == "ltm/node" {
        name_no_monitor(object);
    }
    for secret in ["secret", "passphrase", "proxyCaPassphrase"] {
        if object.contains_key(secret) {
            object.insert(secret.into(), json!("$M$fixture"));
        }
    }
    if object
        .get("fqdn")
        .is_some_and(|fqdn| fqdn.get("tmName").is_some())
    {
        object.entry("address").or_insert_with(|| json!("any6"));
    }
}

/// Whether a change of the object has the code of a tmsh script, which BIG-IP
/// refuses in a transaction.
pub(crate) fn refuses_code(kind: &str, body: &Value) -> bool {
    kind == "cli/script" && body.get("apiAnonymous").is_some()
}

/// The kind and the other words of a line of tmsh after its verb.
fn target<'w>(words: &'w [&'w str]) -> Option<(&'static str, &'w [&'w str])> {
    OPTIONS.iter().find_map(|(kind, _)| {
        let path: Vec<&str> = kind.split('/').collect();
        Some((*kind, words.strip_prefix(path.as_slice())?))
    })
}

fn full(name: &str) -> String {
    format!("/{}", name.trim_start_matches('/'))
}

/// The answer to a command that ends with the name of a secret.
pub(crate) fn without_value(command: &str) -> Option<String> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let [
        "create" | "modify",
        rest @ ..,
        option @ ("passphrase" | "proxy-ca-passphrase" | "secret"),
    ] = &words[..]
    else {
        return None;
    };
    target(rest)?;
    Some(format!("Syntax Error: \"{option}\" requires a value"))
}

/// One line of a tmsh transaction, or `None` for another kind.
pub(crate) fn line(
    objects: &mut Objects,
    generation: u64,
    words: &[&str],
) -> Option<Result<(), String>> {
    let [verb @ ("create" | "modify" | "delete"), rest @ ..] = words else {
        return None;
    };
    let (kind, rest) = target(rest)?;
    let [name, settings @ ..] = rest else {
        return Some(Err("Syntax Error: a name is missing".into()));
    };
    let name = full(name);
    let of_kind = objects.entry(kind.into()).or_default();
    if *verb == "delete" {
        let gone = of_kind.remove(&name).map(|_| ());
        return Some(gone.ok_or_else(|| format!("01020036:3: {name} was not found")));
    }
    let mut fields = Map::new();
    let settings = match settings {
        ["{", inside @ .., "}"] => inside,
        settings => settings,
    };
    // The entries come last in a command.
    let (settings, chain) = match settings.iter().position(|word| *word == "cert-key-chain") {
        Some(at) => (&settings[..at], Some(&settings[at + 1..])),
        None => (settings, None),
    };
    if let Some(chain) = chain {
        let old = of_kind.get(&name);
        let inherits = old.is_some_and(|old| old["inheritCertkeychain"] == "true");
        let old = old.and_then(|old| old[ENTRIES].as_array().cloned());
        let mut entries = old.unwrap_or_default();
        if let Err(refused) = change_entries(&mut entries, inherits, chain) {
            return Some(Err(refused));
        }
        fields.insert(ENTRIES.into(), json!(entries));
    }
    let mut settings = settings.iter();
    let mut block = String::new();
    while let Some(option) = settings.next() {
        match (*option, settings.as_slice().first()) {
            ("fqdn" | "hsts", Some(&"{")) => {
                settings.next();
                block = format!("{option}.");
                continue;
            }
            ("}", _) if !block.is_empty() => {
                block.clear();
                continue;
            }
            _ => {}
        }
        let option = format!("{block}{option}");
        let Some(choice) = options(kind).find(|choice| choice.tmsh == option) else {
            return Some(Err(format!(
                "Syntax Error: \"{option}\" unexpected argument"
            )));
        };
        // The device takes a list of cipher rules only after a verb.
        let is_rules =
            kind == "ltm/cipher/group" && matches!(&*option, "allow" | "exclude" | "require");
        if is_rules {
            match settings.as_slice().first() {
                Some(&"replace-all-with") => _ = settings.next(),
                Some(&"none") => {}
                _ => return Some(Err(format!("Syntax Error: \"{option}\" needs a verb"))),
            }
        }
        let value = match settings.next() {
            Some(&"{") => json!(
                settings
                    .by_ref()
                    .take_while(|w| **w != "}")
                    .collect::<Vec<_>>()
            ),
            Some(word) => rest_value(&choice, word),
            None => return Some(Err(format!("Syntax Error: {option} needs a value"))),
        };
        let (fields, name) = place(&mut fields, choice.rest);
        fields.insert(name, value);
    }
    let fields = Value::Object(fields);
    if *verb == "create" {
        if kind == "ltm/auth/radius-server" && fields["secret"].is_null() {
            return Some(Err("Data Input Error: a value must be provided for \"secret\" attribute when creating \"radius-server\"".into()));
        }
        if of_kind.contains_key(&name) {
            return Some(Err(format!("01020066:3: {name} already exists")));
        }
        let mut created = gtm::object(kind, &name, generation, &fields);
        defaults(kind, &mut created);
        of_kind.insert(name, created);
        return Some(Ok(()));
    }
    let Some(object) = of_kind.get_mut(&name) else {
        return Some(Err(format!("01020036:3: {name} was not found")));
    };
    for (field, value) in fields.as_object().into_iter().flatten() {
        update(object.as_object_mut().expect("an object"), field, value);
    }
    object["generation"] = json!(generation);
    defaults(kind, object);
    Some(Ok(()))
}

/// Takes out the options that a profile has from its parent, if a test gave the
/// own ones.
pub(crate) fn leave_followed(
    own: &std::collections::BTreeMap<String, Vec<String>>,
    object: &mut Value,
) {
    let own = object["fullPath"].as_str().and_then(|name| own.get(name));
    if let (Some(own), Some(object)) = (own, object.as_object_mut()) {
        let always = [
            "kind",
            "name",
            "partition",
            "fullPath",
            "generation",
            "defaultsFrom",
        ];
        object.retain(|name, _| always.contains(&&**name) || own.contains(name));
    }
}

/// The answer to `list` of one object, or `None` for another command. Without
/// `all-properties` it has only the own options.
pub(crate) fn list(state: &crate::State, command: &str) -> Option<Result<String, String>> {
    let objects = &state.gtm;
    let (_, command) = command.split_once("list ")?;
    let words: Vec<&str> = command.split_whitespace().collect();
    let (kind, rest) = target(&words)?;
    let name = full(rest.first()?);
    let Some(object) = objects.get(kind).and_then(|all| all.get(&name)) else {
        return Some(Err(format!("01020036:3: {name} was not found")));
    };
    let own = state.own.get(&name);
    let own = own.filter(|_| !words.contains(&"all-properties"));
    let is_shown = |rest: &str| {
        own.is_none_or(|own| rest == "defaultsFrom" || own.iter().any(|name| name == rest))
    };
    let mut settings = String::new();
    let mut block = "";
    for choice in options(kind).filter(|choice| is_shown(choice.rest)) {
        let (inside, option) = choice.tmsh.split_once('.').unwrap_or(("", choice.tmsh));
        if inside != block {
            let edge = if inside.is_empty() {
                "}"
            } else {
                &format!("{inside} {{")
            };
            let _ = writeln!(settings, "    {edge}");
            block = inside;
        }
        let text = match value(object, choice.rest) {
            None if kind == "ltm/rule" => continue,
            None => "none".to_owned(),
            Some(Value::Array(items)) if items.is_empty() => "none".to_owned(),
            Some(Value::Array(items)) => {
                let items: Vec<_> = items.iter().filter_map(Value::as_str).collect();
                format!("{{ {} }}", items.join(" "))
            }
            Some(Value::String(text)) if choice.tmsh == "renegotiate-size" => {
                let unit = if text.parse::<u64>().is_ok() {
                    "mb"
                } else {
                    ""
                };
                format!("{text}{unit}")
            }
            Some(Value::String(text)) if choice.tmsh == "options" => text.clone(),
            Some(Value::String(text)) if text == NO_MONITOR => text[1..].to_owned(),
            Some(Value::String(text)) => quote(text).into_owned(),
            Some(value) => value.to_string(),
        };
        let _ = writeln!(settings, "    {option} {text}");
    }
    if !block.is_empty() {
        settings.push_str("    }\n");
    }
    if kind == "ltm/profile/client-ssl" {
        settings.push_str(&list_entries(object));
    }
    let code = object["apiAnonymous"]
        .as_str()
        .unwrap_or_default()
        .trim_end();
    let body = match kind {
        "cli/script" => format!("{code}\n{settings}"),
        "ltm/rule" => format!("{settings}{code}\n"),
        _ => settings,
    };
    let component = kind.replace('/', " ");
    let name = name.trim_start_matches('/');
    Some(Ok(format!("{component} {name} {{\n{body}}}\n")))
}

/// A merge of one iRule, with its options before the code, or of one tmsh
/// script, with its options after it. An option that the text leaves out
/// stays.
pub(crate) fn merge(objects: &mut Objects, generation: u64, text: &str) -> Option<()> {
    let (kind, text) = [("ltm/rule", "ltm rule "), ("cli/script", "cli script ")]
        .into_iter()
        .find_map(|(kind, header)| Some((kind, text.strip_prefix(header)?)))?;
    let (name, body) = text.split_once(" {\n")?;
    let mut code = body.trim_end().strip_suffix('}')?.trim_end();
    let mut fields = Map::new();
    loop {
        let split = if kind == "ltm/rule" {
            code.split_once('\n')
        } else {
            code.rsplit_once('\n').map(|(rest, line)| (line, rest))
        };
        let Some((line, rest)) = split else {
            break;
        };
        let words = bigip_conf_tree::tmsh::words(line);
        let [option, value] = words.as_slice() else {
            break;
        };
        let Some(choice) = options(kind).find(|choice| choice.tmsh == option) else {
            break;
        };
        fields.insert(choice.rest.into(), json!(value));
        code = rest;
    }
    fields.insert("apiAnonymous".into(), json!(code));
    let name = full(name);
    let of_kind = objects.entry(kind.into()).or_default();
    let object = of_kind
        .entry(name.clone())
        .or_insert_with(|| gtm::object(kind, &name, generation, &json!({})));
    for (field, value) in fields {
        object[field] = value;
    }
    object["generation"] = json!(generation);
    defaults(kind, object);
    Some(())
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The conditions and the actions of a rule of an LTM policy. Each of the two
//! fields is text with one line for each condition or action, in the words of
//! tmsh, such as `http-host host values { www.example.com }` and
//! `forward select pool /P/web`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use bigip_object::Kind;

/// The kind of a rule.
pub const RULE: &str = "ltm/policy/rules";
/// The field with the conditions.
pub const CONDITIONS: &str = "conditions";
/// The field with the actions.
pub const ACTIONS: &str = "actions";

const VALUES: &str = "values";
/// The words that take a value in a condition. Each other word stands alone.
const OF_CONDITION: [&str; 5] = ["app-service", "datagroup", "index", "name", VALUES];
/// The words that take a value in an action.
const OF_ACTION: [&str; 49] = [
    "app-service",
    "application",
    "category",
    "clone-pool",
    "code",
    "content",
    "domain",
    "expiry",
    "expiry-secs",
    "expression",
    "extension",
    "facility",
    "fallback-pool",
    "from-profile",
    "host",
    "ifile",
    "internal-virtual",
    "ip-address",
    "key",
    "length",
    "location",
    "member",
    "message",
    "name",
    "netmask",
    "nexthop",
    "node",
    "offset",
    "path",
    "policy",
    "pool",
    "port",
    "priority",
    "profile",
    "protocol",
    "query-string",
    "rateclass",
    "scheme",
    "script",
    "snat",
    "snatpool",
    "status",
    "text",
    "timeout",
    "value",
    "virtual",
    "vlan",
    "vlan-id",
    VALUES,
];
/// The words that take a whole number. The device shows 0 for one that is not set.
const NUMBERS: [&str; 9] = [
    "code",
    "expiry-secs",
    "index",
    "length",
    "offset",
    "port",
    "status",
    "timeout",
    "vlan-id",
];
/// The words that the device adds when the opposite one is not there.
const IMPLIED: [&str; 6] = [
    "case-insensitive",
    "equals",
    "external",
    "present",
    "remote",
    "request",
];
/// The words that name an object, with the kinds that it can have.
const OBJECTS: [(&str, &[&str]); 10] = [
    ("clone-pool", &["ltm/pool"]),
    (
        "datagroup",
        &["ltm/data-group/internal", "ltm/data-group/external"],
    ),
    ("fallback-pool", &["ltm/pool"]),
    ("ifile", &["ltm/ifile"]),
    ("internal-virtual", &["ltm/virtual"]),
    ("policy", &["asm/policy", "ltm/policy"]),
    ("pool", &["ltm/pool"]),
    ("rateclass", &["net/rate-shaping/class"]),
    ("snatpool", &["ltm/snatpool"]),
    ("virtual", &["ltm/virtual"]),
];

/// Whether the field has the conditions or the actions of a rule.
#[must_use]
pub fn is_policy_text(kind: &Kind, field: &str) -> bool {
    matches!(field, CONDITIONS | ACTIONS) && kind.path() == RULE
}

/// Whether a word of this field takes a value.
#[must_use]
pub fn takes_value(field: &str, word: &str) -> bool {
    value_words(field).contains(&word)
}

/// The words of this field that take a value.
#[must_use]
pub fn value_words(field: &str) -> &'static [&'static str] {
    if field == CONDITIONS {
        &OF_CONDITION
    } else {
        &OF_ACTION
    }
}

/// Whether the value of a word is a whole number.
#[must_use]
pub fn is_number(word: &str) -> bool {
    NUMBERS.contains(&word)
}

/// Whether the device adds a word by itself, when its opposite is not there.
#[must_use]
pub fn is_implied(word: &str) -> bool {
    IMPLIED.contains(&word)
}

/// The kinds of the object that a word names. Empty for another word.
#[must_use]
pub fn object_kinds(word: &str) -> &'static [&'static str] {
    OBJECTS
        .iter()
        .find(|(name, _)| *name == word)
        .map_or(&[], |(_, kinds)| kinds)
}

/// One condition or one action.
#[derive(Clone, Debug, Default)]
pub struct Term {
    /// The words that stand alone. The first one is the type, such as `forward`.
    flags: Vec<String>,
    /// The words with a value. Only `values` has more than one.
    settings: BTreeMap<String, Vec<String>>,
    /// The words that the device adds by itself. They are no part of the text.
    implied: BTreeSet<&'static str>,
}

impl Term {
    /// Adds a word that stands alone.
    pub fn flag(&mut self, word: &str) {
        if let Some(word) = IMPLIED.iter().find(|implied| **implied == word) {
            self.implied.insert(word);
        } else if !self.flags.iter().any(|flag| flag == word) {
            self.flags.push(word.into());
        }
    }

    /// The words that the source showed, and that the device adds by itself.
    pub fn implied(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.implied.iter().copied()
    }

    /// Adds a word with its values. A number 0 means that the word is not set.
    pub fn set(&mut self, word: &str, values: Vec<String>) {
        if !(is_number(word) && values == ["0"]) {
            self.settings.insert(word.into(), values);
        }
    }

    /// Puts the type first, for a source that gives the words in another order.
    pub fn type_first(&mut self) {
        self.flags
            .sort_by_key(|word| (type_rank(word), word.clone()));
    }

    /// The words that stand alone, with the type first.
    #[must_use]
    pub fn flags(&self) -> &[String] {
        &self.flags
    }

    /// The words that have a value.
    #[must_use]
    pub fn settings(&self) -> &BTreeMap<String, Vec<String>> {
        &self.settings
    }
}

/// A persistence action also has the word of its method, such as `source-address`,
/// so its own word goes before each other type.
fn type_rank(word: &str) -> u8 {
    const TYPES: [&str; 28] = [
        "asm",
        "avr",
        "bot-defense",
        "cache",
        "ce",
        "client-ssl",
        "compress",
        "cpu-usage",
        "decompress",
        "forward",
        "geoip",
        "http",
        "l7dos",
        "log",
        "ltm-policy",
        "pem",
        "request-adapt",
        "response-adapt",
        "server-ssl",
        "set-variable",
        "ssl-cert",
        "ssl-extension",
        "tcl",
        "tcp",
        "tcp-nagle",
        "wam",
        "websocket",
        "classify",
    ];
    match word {
        "persist" => 0,
        _ if TYPES.contains(&word) || word.starts_with("http-") => 1,
        _ => 2,
    }
}

/// The order of the words, and of the values of a condition, has no meaning.
impl PartialEq for Term {
    fn eq(&self, other: &Self) -> bool {
        let flags = |term: &Self| term.flags.iter().cloned().collect::<BTreeSet<_>>();
        let settings = |term: &Self| {
            let all = term.settings.iter();
            all.map(|(word, values)| (word.clone(), values.iter().cloned().collect()))
                .collect::<BTreeMap<String, BTreeSet<String>>>()
        };
        flags(self) == flags(other) && settings(self) == settings(other)
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut words = self.flags.clone();
        for (word, values) in &self.settings {
            words.push(word.clone());
            let values: Vec<_> = values.iter().map(|value| quoted(value)).collect();
            words.push(if word == VALUES {
                format!("{{ {} }}", values.join(" "))
            } else {
                values.join(" ")
            });
        }
        f.write_str(&words.join(" "))
    }
}

fn quoted(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-./:%,+=@~*?&".contains(&b));
    if plain {
        word.into()
    } else {
        format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// The text of the conditions or the actions.
#[must_use]
pub fn text(terms: &[Term]) -> String {
    let lines: Vec<_> = terms.iter().map(Term::to_string).collect();
    lines.join("\n")
}

/// Reads the conditions or the actions of a rule.
///
/// # Errors
/// The text of the problem, for a line that is not in the words of tmsh.
pub fn parse(field: &str, text: &str) -> Result<Vec<Term>, String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| term(field, line).map_err(|why| format!("{field}: {why} in `{line}`")))
        .collect()
}

/// Reads one condition or one action.
///
/// # Errors
/// The text of the problem, for a text that is not in the words of tmsh.
pub fn term(field: &str, line: &str) -> Result<Term, String> {
    let mut tokens = tokens(line)?.into_iter();
    let mut term = Term::default();
    while let Some((word, bare)) = tokens.next() {
        let is_word = bare
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !is_word {
            return Err(format!("{word} is not a word of tmsh"));
        }
        if !takes_value(field, &word) {
            term.flag(&word);
            continue;
        }
        let first = tokens
            .next()
            .ok_or_else(|| format!("{word} has no value"))?;
        let values = if word != VALUES {
            if first.1 && matches!(first.0.as_str(), "{" | "}") {
                return Err(format!("{word} takes one value"));
            }
            vec![first.0]
        } else if first == ("{".to_owned(), true) {
            let mut values = Vec::new();
            loop {
                match tokens.next() {
                    Some((end, true)) if end == "}" => break,
                    Some((value, _)) => values.push(value),
                    None => return Err("values has no closing brace".into()),
                }
            }
            values
        } else {
            return Err("values needs braces around its list".into());
        };
        if is_number(&word) && values[0].parse::<u32>().is_err() {
            return Err(format!("{word} needs a whole number"));
        }
        term.set(&word, values);
    }
    if term.flags.is_empty() {
        return Err("the type is missing".into());
    }
    Ok(term)
}

/// The words of a line, each with a mark for a word without quotes.
fn tokens(line: &str) -> Result<Vec<(String, bool)>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&next) = chars.peek() {
        if next.is_whitespace() {
            chars.next();
            continue;
        }
        let mut word = String::new();
        if next == '"' {
            chars.next();
            loop {
                match chars.next() {
                    Some('"') => break,
                    Some('\\') => word.extend(chars.next()),
                    Some(c) => word.push(c),
                    None => return Err("a quote is not closed".into()),
                }
            }
            out.push((word, false));
        } else {
            while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
                word.push(c);
            }
            out.push((word, true));
        }
    }
    Ok(out)
}

/// Whether two texts have the same conditions or actions, in the same order.
#[must_use]
pub fn same(field: &str, one: &str, other: &str) -> bool {
    one == other
        || matches!((parse(field, one), parse(field, other)), (Ok(one), Ok(other)) if one == other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_that_the_device_adds_have_no_meaning() {
        for (field, short, long) in [
            (
                CONDITIONS,
                "http-host host values { a.example b.example }",
                "http-host request host case-insensitive external index 0 remote values { b.example a.example } present",
            ),
            (
                ACTIONS,
                "forward select pool /P/web",
                "select pool /P/web forward request code 0 port 0",
            ),
        ] {
            assert!(same(field, short, long), "{field}");
        }
        for other in [
            "http-host host values { a.example }",
            "http-host host not values { a.example b.example }",
            "http-host host case-sensitive values { a.example b.example }",
        ] {
            let one = "http-host host values { a.example b.example }";
            assert!(!same(CONDITIONS, one, other), "{other}");
        }
        let (one, other) = ("asm enable\nforward", "forward\nasm enable");
        assert!(!same(ACTIONS, one, other));
    }

    #[test]
    fn a_line_goes_through_the_text_without_a_change() {
        for line in [
            r#"http-header insert name X-A value "a \"b\" \\ { c }""#,
            r#"http-reply redirect location "https://www.example.com[HTTP::uri]""#,
            r#"http-header insert name X-A value """#,
        ] {
            let terms = parse(ACTIONS, line).unwrap();
            assert_eq!(text(&terms), line);
        }
        assert_eq!(parse(ACTIONS, "\n \n").unwrap(), []);
    }

    #[test]
    fn a_line_that_is_not_complete_has_a_reason() {
        for (field, line, why) in [
            (ACTIONS, "forward pool", "pool has no value"),
            (ACTIONS, "pool /P/web", "the type is missing"),
            (ACTIONS, "forward { }", "{ is not a word"),
            (ACTIONS, "http-reply redirect location \"x", "not closed"),
            (ACTIONS, "http-reply status ok", "whole number"),
            (CONDITIONS, "http-host host values a", "needs braces"),
            (CONDITIONS, "http-host host values { a", "closing brace"),
        ] {
            let problem = parse(field, line).unwrap_err();
            assert!(problem.contains(why), "{line}: {problem}");
        }
    }
}

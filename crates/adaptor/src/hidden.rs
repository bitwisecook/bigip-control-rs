// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Hides the secrets in what a source gave, before a view or an observation has
//! it. Text that the catalogue does not describe can hold a secret in a nested
//! block, so each word after the name of a secret goes too.

use bigip_call::secret::is_secret;
use bigip_object::{FieldState, Input, Value, ValueRange};
use serde_json::Value as Json;

/// What a view shows of the value of a secret. `None` for no value.
fn shown(value: &str) -> Option<Box<str>> {
    match crate::sealed(&FieldState::explicit(Value::Text(value.into()))) {
        FieldState::Opaque(shown) => Some(shown),
        _ => None,
    }
}

/// Hides each secret of an object and its parts.
pub(crate) fn hide(input: &mut Input) {
    use bigip_planner::variables::{RANGE, is_secret_of, is_variable};
    let kind = input.kind.path();
    let range = input.words.get(RANGE).map(|text| ValueRange::read(text));
    let object = input.name.clone().unwrap_or_default();
    let variable = is_variable(&input.kind);
    let secret = |name: &str| is_secret_of(&input.kind, &object, range.as_ref(), name);
    for (name, text) in &mut input.words {
        // A variable shows this text for no value.
        if variable && **text == *"<null>" {
            continue;
        }
        if secret(name) {
            if let Some(shown) = shown(bigip_conf_tree::tmsh::unquote(text)) {
                *text = shown;
            }
        } else {
            hide_text(&kind, text);
        }
    }
    for (name, texts) in &mut input.lists {
        for text in texts {
            if !secret(name) {
                hide_text(&kind, text);
            } else if let Some(shown) = shown(bigip_conf_tree::tmsh::unquote(text)) {
                *text = shown;
            }
        }
    }
    for text in &mut input.unread {
        hide_text(&kind, text);
    }
    input.parts.iter_mut().for_each(hide);
    input.blocks.values_mut().flatten().for_each(hide);
}

/// Hides each secret in a text of tmsh or JSON.
pub(crate) fn hide_text(kind: &str, text: &mut Box<str>) {
    let changed = match serde_json::from_str::<Json>(text) {
        Ok(mut value @ (Json::Object(_) | Json::Array(_))) => {
            hide_json(kind, false, &mut value).then(|| value.to_string())
        }
        _ => hide_words(kind, text),
    };
    if let Some(changed) = changed {
        *text = changed.into();
    }
}

fn hide_json(kind: &str, secret: bool, value: &mut Json) -> bool {
    match value {
        Json::String(text) if secret || text.starts_with("$M$") => {
            let shown = shown(text).filter(|shown| **shown != **text);
            if let Some(shown) = &shown {
                *text = shown.to_string();
            }
            shown.is_some()
        }
        Json::Number(_) if secret => {
            *value = crate::CLEAR.into();
            true
        }
        Json::Array(items) => {
            let mut any = false;
            for item in items {
                any |= hide_json(kind, secret, item);
            }
            any
        }
        Json::Object(fields) => {
            let mut any = false;
            for (name, value) in fields {
                any |= hide_json(kind, secret || is_secret(kind, name), value);
            }
            any
        }
        _ => false,
    }
}

/// The text of tmsh with its secrets hidden. `None` if it has none.
fn hide_words(kind: &str, text: &str) -> Option<String> {
    let mut out = String::new();
    let mut copied = 0;
    let mut depth = 0_usize;
    // The depth of the block that has the values of a secret.
    let mut inside = None;
    let mut after = false;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let start = at;
        at += c.len_utf8();
        match c {
            '\n' => after = false,
            c if c.is_whitespace() => {}
            '{' => {
                depth += 1;
                if after && inside.is_none() {
                    inside = Some(depth);
                }
                after = false;
            }
            '}' => {
                if inside == Some(depth) {
                    inside = None;
                }
                depth = depth.saturating_sub(1);
                after = false;
            }
            _ => {
                at = end_of_word(text, start);
                let word = bigip_conf_tree::tmsh::unquote(&text[start..at]);
                if (after || inside.is_some() || word.starts_with("$M$"))
                    && let Some(shown) = shown(word)
                {
                    out.push_str(&text[copied..start]);
                    out.extend(["\"", &shown, "\""]);
                    copied = at;
                }
                after = !after && is_secret(kind, word);
            }
        }
    }
    (copied > 0).then(|| out + &text[copied..])
}

/// The end of the word or the text in quotes that starts at a place.
fn end_of_word(text: &str, start: usize) -> usize {
    let rest = &text[start..];
    let quoted = rest.starts_with('"');
    let mut escaped = false;
    for (index, c) in rest.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' if quoted => return start + index + 1,
            c if !quoted && (c.is_whitespace() || matches!(c, '{' | '}')) => return start + index,
            _ => {}
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_after_the_name_of_a_secret_is_hidden() {
        let cases = [
            ("{ password a user b }", "{ password \"<clear>\" user b }"),
            (
                "x { secret \"a \\\" b\"\n note c }",
                "x { secret \"<clear>\"\n note c }",
            ),
            (
                "{ api-key { a b } note c }",
                "{ api-key { \"<clear>\" \"<clear>\" } note c }",
            ),
            ("{ password none\n note c }", "{ password none\n note c }"),
            ("{ password\n note c }", "{ password\n note c }"),
            ("{ community 65000:1 }", "{ community 65000:1 }"),
            (
                r#"{"a":[{"apiKey":"k"}],"note":"c"}"#,
                r#"{"a":[{"apiKey":"<clear>"}],"note":"c"}"#,
            ),
            (r#"{"secret":""}"#, r#"{"secret":""}"#),
        ];
        for (text, wanted) in cases {
            let mut hidden = text.into();
            hide_text("net/routing/route-map", &mut hidden);
            assert_eq!(&*hidden, wanted);
            hide_text("net/routing/route-map", &mut hidden);
            assert_eq!(&*hidden, wanted, "a second time changes nothing");
        }
        let mut trap: Box<str> = "{ community public }".into();
        hide_text("sys/snmp", &mut trap);
        assert_eq!(&*trap, "{ community \"<clear>\" }");
        let mut encrypted: Box<str> = "{ word $M$ab$c2VjcmV0 }".into();
        hide_text("sys/snmp", &mut encrypted);
        assert!(
            encrypted.starts_with("{ word \"<encrypted> "),
            "{encrypted}"
        );
    }
}

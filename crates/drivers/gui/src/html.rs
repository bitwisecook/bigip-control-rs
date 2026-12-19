// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The forms of a page, as the page gives them. The reader is small and
//! tolerant: it reads tags and attributes, and keeps the elements that are
//! open, so it knows when a field is inside a hidden element. It does not
//! run the scripts of the page.

/// The tag of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    /// `<input>`.
    Input,
    /// `<select>`.
    Select,
    /// `<textarea>`.
    Textarea,
}

/// One option of a select.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The value that the option sends.
    pub value: String,
    /// The text that the option shows.
    pub text: String,
    /// The page marks it selected.
    pub selected: bool,
}

/// One field of a form, as the page gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one boolean attribute of the page"
)]
pub struct Field {
    /// The tag.
    pub tag: Tag,
    /// The `type` of an input, in lower case; `text` when the page gives
    /// none. Empty for a select or a textarea.
    pub kind: String,
    /// The name.
    pub name: String,
    /// The `id`, if the page gives one.
    pub id: Option<String>,
    /// The value: the `value` of an input, or the text of a textarea.
    pub value: String,
    /// A checkbox or a radio button that the page marks checked.
    pub checked: bool,
    /// The page marks it disabled.
    pub disabled: bool,
    /// A select that takes more than one option.
    pub multiple: bool,
    /// The options of a select.
    pub options: Vec<Choice>,
    /// The `submit` attribute, such as `all` or `always`.
    pub submit: Option<String>,
    /// The field, or an element around it, has `display: none` in its
    /// style, and that element is not marked `display="advanced"`.
    pub hidden: bool,
}

/// One form of a page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Form {
    /// The name.
    pub name: String,
    /// The action.
    pub action: String,
    /// The method, in lower case.
    pub method: String,
    /// The fields, in the order of the page.
    pub fields: Vec<Field>,
}

impl Form {
    /// The first field with this name.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}

/// One tag of the text.
struct Token<'a> {
    name: String,
    close: bool,
    attributes: Vec<(String, String)>,
    /// The text after the tag, up to the next tag.
    text: &'a str,
}

/// Elements that have no end tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Reads the value of a character reference, or the text as it is.
#[must_use]
pub fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        if let Some(ch) = ch {
            out.push(ch);
            rest = &rest[end + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

fn attributes(text: &str) -> Vec<(String, String)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let name = text[start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let value = if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let from = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let value = &text[from..i];
                i += 1;
                value
            } else {
                let from = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                &text[from..i]
            };
            out.push((name, unescape(value)));
        } else {
            out.push((name, String::new()));
        }
    }
    out
}

/// The tags of the text. Comments, scripts and styles are skipped.
fn tokens(html: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut rest = html;
    let mut skip_to: Option<&str> = None;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        if let Some(end_tag) = skip_to {
            match find_ascii_ci(rest, end_tag) {
                Some(found) => {
                    rest = &rest[found..];
                    skip_to = None;
                }
                None => break,
            }
            continue;
        }
        if let Some(body) = rest.strip_prefix("<!--") {
            rest = body.find("-->").map_or("", |end| &body[end + 3..]);
            continue;
        }
        let Some(end) = tag_end(rest) else { break };
        let inner = &rest[1..end];
        rest = &rest[end + 1..];
        let (close, inner) = inner
            .strip_prefix('/')
            .map_or((false, inner), |inner| (true, inner));
        let name_end = inner
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        if name.is_empty() || name.starts_with('!') || name.starts_with('?') {
            continue;
        }
        let text_end = rest.find('<').unwrap_or(rest.len());
        let token = Token {
            close,
            attributes: if close {
                Vec::new()
            } else {
                attributes(&inner[name_end..])
            },
            text: &rest[..text_end],
            name,
        };
        if !token.close && (token.name == "script" || token.name == "style") {
            skip_to = Some(if token.name == "script" {
                "</script"
            } else {
                "</style"
            });
        }
        out.push(token);
    }
    out
}

/// The end of a tag, outside quoted attribute values.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, &b) in text.as_bytes().iter().enumerate().skip(1) {
        match quote {
            Some(q) if b == q => quote = None,
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            _ => {}
        }
    }
    None
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    (0..=h.len().checked_sub(n.len())?).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

fn attribute<'t>(token: &'t Token<'_>, name: &str) -> Option<&'t str> {
    token
        .attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// An element hides what it holds: its style has `display: none`, and it is
/// not marked `display="advanced"`, as the submit of the GUI reads it.
fn hides(token: &Token<'_>) -> bool {
    let none = attribute(token, "style").is_some_and(|style| {
        style
            .to_ascii_lowercase()
            .replace(char::is_whitespace, "")
            .contains("display:none")
    });
    none && attribute(token, "display") != Some("advanced")
}

/// A field of a form from its tag.
fn field_of(token: &Token<'_>, name: &str, hidden_around: bool) -> Field {
    let tag = match token.name.as_str() {
        "input" => Tag::Input,
        "select" => Tag::Select,
        _ => Tag::Textarea,
    };
    let value = match tag {
        // A browser drops one line break at the start.
        Tag::Textarea => {
            let text = unescape(token.text);
            text.strip_prefix("\r\n")
                .or_else(|| text.strip_prefix('\n'))
                .map_or(text.clone(), str::to_owned)
        }
        _ => attribute(token, "value").unwrap_or_default().to_owned(),
    };
    Field {
        tag,
        kind: if tag == Tag::Input {
            attribute(token, "type")
                .unwrap_or("text")
                .to_ascii_lowercase()
        } else {
            String::new()
        },
        name: name.to_owned(),
        id: attribute(token, "id")
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        value,
        checked: attribute(token, "checked").is_some(),
        disabled: attribute(token, "disabled").is_some(),
        multiple: attribute(token, "multiple").is_some(),
        options: Vec::new(),
        submit: attribute(token, "submit")
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        hidden: hidden_around || hides(token),
    }
}

/// The forms of a page.
#[must_use]
pub fn forms(html: &str) -> Vec<Form> {
    let mut out: Vec<Form> = Vec::new();
    // The elements that are open, each with whether it hides its content.
    let mut open: Vec<(String, bool)> = Vec::new();
    let mut form: Option<Form> = None;
    let mut select: Option<Field> = None;
    for token in tokens(html) {
        if token.close {
            if let Some(at) = open.iter().rposition(|(name, _)| *name == token.name) {
                open.truncate(at);
            }
            match token.name.as_str() {
                "select" => {
                    if let (Some(field), Some(form)) = (select.take(), form.as_mut()) {
                        form.fields.push(field);
                    }
                }
                "form" => out.extend(form.take()),
                _ => {}
            }
            continue;
        }
        let hidden_around = open.iter().any(|(_, hides)| *hides);
        match token.name.as_str() {
            "form" => {
                out.extend(form.take());
                form = Some(Form {
                    name: attribute(&token, "name").unwrap_or_default().to_owned(),
                    action: attribute(&token, "action").unwrap_or_default().to_owned(),
                    method: attribute(&token, "method")
                        .unwrap_or("get")
                        .to_ascii_lowercase(),
                    fields: Vec::new(),
                });
            }
            "input" | "textarea" | "select" if form.is_some() => {
                let Some(name) = attribute(&token, "name") else {
                    if token.name != "input" {
                        open.push((token.name.clone(), hides(&token)));
                    }
                    continue;
                };
                let field = field_of(&token, name, hidden_around);
                let tag = field.tag;
                match tag {
                    Tag::Select => {
                        open.push((token.name.clone(), hides(&token)));
                        select = Some(field);
                    }
                    Tag::Textarea => {
                        open.push((token.name.clone(), hides(&token)));
                        if let Some(form) = form.as_mut() {
                            form.fields.push(field);
                        }
                    }
                    Tag::Input => {
                        if let Some(form) = form.as_mut() {
                            form.fields.push(field);
                        }
                    }
                }
            }
            "option" => {
                if let Some(select) = select.as_mut() {
                    let text = unescape(token.text).trim().to_owned();
                    select.options.push(Choice {
                        value: attribute(&token, "value")
                            .map_or_else(|| text.clone(), str::to_owned),
                        text,
                        selected: attribute(&token, "selected").is_some(),
                    });
                }
            }
            name if !VOID.contains(&name) => open.push((name.to_owned(), hides(&token))),
            _ => {}
        }
    }
    out.extend(form);
    out
}

/// The messages that a page shows in its message boxes, such as a refusal of
/// a form.
#[must_use]
pub fn messages(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in tokens(html) {
        if token.close || token.name != "div" {
            continue;
        }
        let class = attribute(&token, "class").unwrap_or_default();
        if class
            .split_whitespace()
            .any(|c| c == "warning" || c == "error")
        {
            let text = unescape(token.text).trim().to_owned();
            if !text.is_empty() {
                out.push(text);
            }
        }
    }
    out
}

/// The targets of the links of a page, in order, as the page gives them.
#[must_use]
pub fn links(html: &str) -> Vec<String> {
    tokens(html)
        .iter()
        .filter(|t| !t.close && t.name == "a")
        .filter_map(|t| attribute(t, "href").map(str::to_owned))
        .collect()
}

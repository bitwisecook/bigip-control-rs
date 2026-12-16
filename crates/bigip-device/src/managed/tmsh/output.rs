// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::fmt;

use bigip_conf_tree::parser::helpers::{parse_property_occurrences, scan_blocks, unquote};
use serde::Serialize;

use super::{Answer, component::Component};

/// The answer to a [`Query`](super::Query).
#[derive(Clone, Eq, PartialEq, Serialize)]
pub struct Output {
    /// The output as tmsh wrote it, without the warnings.
    pub text: String,
    /// What tmsh tells about the component, for example that it is deprecated.
    pub warnings: Vec<String>,
    /// The options that the driver added and the component accepted. Without
    /// `raw`, tmsh can round a number.
    pub options: Vec<&'static str>,
    /// One entry for each object. The list is empty if there are no objects.
    /// It is `None` if the output is a table or other text.
    pub entries: Option<Vec<Entry>>,
}

/// Configuration can contain secrets, so this does not show it.
impl fmt::Debug for Output {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Output")
            .field("bytes", &self.text.len())
            .field("warnings", &self.warnings)
            .field("options", &self.options)
            .field("entries", &self.entries.as_ref().map(Vec::len))
            .finish_non_exhaustive()
    }
}

/// One object in the output.
#[derive(Clone, Eq, PartialEq, Serialize)]
pub struct Entry {
    /// The text before the brace, for example `ltm pool web`.
    pub header: String,
    /// The name of the object, with its folder if the object is in one. It is
    /// `None` if the component has only one object, or if the header does not
    /// start with the component.
    pub name: Option<String>,
    /// The text in the braces. For an iRule or a script, this is its source.
    /// tmsh can write some settings before it, for example the partition.
    pub body: String,
}

/// Configuration can contain secrets, so this shows only the header.
impl fmt::Debug for Entry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Entry")
            .field("header", &self.header)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Entry {
    /// Returns each setting and its value as tmsh writes them, in their order.
    /// The value of a group or a list includes its braces.
    ///
    /// The body of an iRule or a script has no settings.
    pub fn settings(&self) -> impl Iterator<Item = (String, String)> {
        parse_property_occurrences(&self.body)
            .into_iter()
            .map(|property| (property.key, property.value))
    }
}

impl Output {
    /// `folder` is the folder of the session. It goes in front of a name that
    /// tmsh shows relative to it.
    pub(super) fn new(
        answer: Answer,
        options: &[&'static str],
        component: &Component,
        folder: Option<&str>,
    ) -> Self {
        let Answer { text, warnings } = answer;
        let entries = entries(&text, component, folder);
        Self {
            text,
            warnings,
            options: options.into(),
            entries,
        }
    }

    /// Adds the objects of a different level of folders.
    pub(super) fn add(&mut self, other: Self) {
        if self.text == other.text {
            return;
        }
        self.text += &other.text;
        self.entries = match (self.entries.take(), other.entries) {
            (Some(mut entries), Some(others)) => {
                for entry in others {
                    if !entries.contains(&entry) {
                        entries.push(entry);
                    }
                }
                Some(entries)
            }
            _ => None,
        };
    }
}

/// The modules of tmsh. They show where an object starts in a read of all
/// modules, because a line of an iRule can look like the start of an object.
const MODULES: [&str; 21] = [
    "analytics",
    "api-protection",
    "apm",
    "asm",
    "auth",
    "cli",
    "cm",
    "gtm",
    "ilx",
    "ltm",
    "mgmt",
    "net",
    "pem",
    "saas",
    "security",
    "subscriber-management",
    "sys",
    "util",
    "vcmp",
    "wam",
    "wom",
];

fn entries(text: &str, component: &Component, folder: Option<&str>) -> Option<Vec<Entry>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    let (blocks, complete) = scan_blocks(text, |_| {});
    let prefix = if component.is_root() {
        ""
    } else {
        component.as_str()
    };
    let is_start = |line: &str| {
        if prefix.is_empty() {
            return line.contains('{')
                && line
                    .split_once(' ')
                    .is_some_and(|(module, _)| MODULES.contains(&module));
        }
        line.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(' ') && rest.contains('{'))
    };
    let stanzas = if complete && !blocks.iter().any(|block| block.body.lines().any(is_start)) {
        blocks
            .into_iter()
            .map(|block| (block.header, block.body))
            .collect()
    } else {
        by_line(text, is_start)?
    };
    let entries = stanzas.into_iter().map(|(header, body)| Entry {
        name: header
            .strip_prefix(prefix)
            .and_then(|rest| {
                if prefix.is_empty() {
                    Some(rest)
                } else {
                    rest.strip_prefix(' ')
                }
            })
            .map(|name| entry_name(name.trim(), folder)),
        header,
        body,
    });
    Some(entries.collect())
}

/// Divides the output at each line that starts an object.
///
/// The source of an iRule can have one `"` in a comment. Then the quotes do not
/// show where the object ends.
fn by_line(text: &str, is_start: impl Fn(&str) -> bool) -> Option<Vec<(String, String)>> {
    let mut stanzas: Vec<String> = Vec::new();
    for line in text.split_inclusive('\n') {
        if is_start(line) {
            stanzas.push(line.into());
        } else if let Some(stanza) = stanzas.last_mut() {
            stanza.push_str(line);
        } else if !line.trim().is_empty() {
            return None;
        }
    }
    let parts = stanzas.iter().map(|stanza| {
        let (header, body) = stanza.split_once('{')?;
        let body = body.trim_end().strip_suffix('}')?;
        Some((header.trim().to_owned(), body.to_owned()))
    });
    parts
        .collect::<Option<Vec<_>>>()
        .filter(|parts| !parts.is_empty())
}

/// A read of a module also gives the rest of the component, for example
/// `pool Common/web`, and a report gives `slot 0`. Neither is a path.
fn entry_name(name: &str, folder: Option<&str>) -> String {
    if name.contains(' ') && !name.starts_with('"') {
        return name.into();
    }
    full_name(unquote(name), folder)
}

/// In the root folder, only the name of an object in a folder has a `/`. The
/// name of an interface, for example, has none.
fn full_name(name: &str, folder: Option<&str>) -> String {
    match folder {
        Some("/") if name.contains('/') && !name.starts_with('/') => format!("/{name}"),
        Some(folder) if folder != "/" && !name.starts_with('/') => format!("{folder}/{name}"),
        _ => name.into(),
    }
}

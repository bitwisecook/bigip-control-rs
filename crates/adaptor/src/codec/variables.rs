// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The database variables in the text of tmsh, and in the `BigDB.dat` files of
//! an archive.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use bigip_driver_archive::{ConfigSet, Scope};
use bigip_object::Input;
use bigip_planner::variables::{KIND, VALUE};

/// The fields that only a file gives.
pub(crate) const FROM_FILE: [&str; 2] = ["description", "realm"];

/// The listing of tmsh in the form that the text reader takes. A `list sys db`
/// gives quotes and backslashes in a value without a backslash before them, such
/// as `value "a "b" c"`. Each setting has one line, because the device refuses a
/// line break in a value.
pub(crate) fn readable(listing: &str) -> Cow<'_, str> {
    if !listing.contains("sys db ") {
        return listing.into();
    }
    let mut variable = false;
    let mut text = String::with_capacity(listing.len());
    for line in listing.split_inclusive('\n') {
        let setting = line.trim_end();
        if !line.starts_with(' ') {
            variable = setting.starts_with("sys db ");
        }
        let value = setting
            .strip_suffix('"')
            .and_then(|setting| setting.split_once(" \""))
            .filter(|(_, value)| variable && value.contains(['"', '\\']));
        if let Some((name, value)) = value {
            let value = value.replace('\\', "\\\\").replace('"', "\\\"");
            text.extend([name, " \"", &value, "\"\n"]);
        } else {
            text.push_str(line);
        }
    }
    text.into()
}

/// The variables of the active file of an archive, in the form of a reply of the
/// device. A UCS has this file, and a `QKView` also has the file of the defaults,
/// which describes the variables.
pub(crate) fn from_archive(set: &ConfigSet) -> Vec<Input> {
    let text = |scope| {
        let bytes = set.scope(scope).next().and_then(|file| file.bytes());
        bytes.map(String::from_utf8_lossy)
    };
    let Some(active) = text(Scope::Variables) else {
        return vec![];
    };
    let defaults = text(Scope::VariableDefaults);
    let described: BTreeMap<_, _> = defaults
        .iter()
        .flat_map(|defaults| entries(defaults))
        .map(|entry| (entry.name, entry.comment))
        .collect();
    let input = |entry: Entry<'_>| {
        let mut input = Input::new(KIND, &entry.name);
        let mut give = |field: &str, text: Option<String>| match text {
            Some(text) => {
                input.words.insert(field.into(), text.into());
            }
            None => {
                input.not_given.insert(field.into());
            }
        };
        let setting = |name| entry.settings.get(name).map(|text| (*text).to_owned());
        // The file leaves a value out when the variable has its default, but also
        // when only the running device has the value.
        give(VALUE, setting("value"));
        give("default-value", setting("default"));
        give("value-range", range(&entry.settings));
        give("scf-config", setting("scf_config"));
        give("realm", setting("realm").map(|realm| realm.to_lowercase()));
        let comment = described.get(&entry.name).cloned();
        give("description", comment.filter(|text| !text.is_empty()));
        input
    };
    entries(&active).into_iter().map(input).collect()
}

/// One variable of a file.
struct Entry<'t> {
    /// The name in lower case, as the device shows it.
    name: String,
    settings: BTreeMap<&'t str, &'t str>,
    /// The comment immediately before it.
    comment: String,
}

fn entries(text: &str) -> Vec<Entry<'_>> {
    let mut entries: Vec<Entry<'_>> = vec![];
    let mut comment: Vec<&str> = vec![];
    let mut ended = false;
    for line in text.lines() {
        if let Some(line) = line.strip_prefix('#') {
            let line = line.trim();
            // A blank line or a rule ends the comment about something else.
            if ended || line.starts_with("---") {
                comment.clear();
            }
            ended = false;
            comment.extend((!line.is_empty() && !line.starts_with("---")).then_some(line));
        } else if let Some(name) = line.trim_end().strip_prefix('[') {
            entries.push(Entry {
                name: name.trim_end_matches(']').to_lowercase(),
                settings: BTreeMap::new(),
                comment: std::mem::take(&mut comment).join(" "),
            });
        } else if let Some((name, value)) = line.split_once('=') {
            if let Some(entry) = entries.last_mut() {
                entry.settings.insert(name.trim(), value);
            }
        } else {
            ended = true;
        }
    }
    entries
}

/// The text that a reply has as `value-range`. A type that is not known gives
/// none.
fn range(settings: &BTreeMap<&str, &str>) -> Option<String> {
    let limits = |names: [&str; 2]| {
        let given = ["min", "max"].into_iter().zip(names);
        let given = given.filter_map(|(name, shown)| Some((shown, settings.get(name)?)));
        given.fold(String::new(), |text, (name, value)| {
            format!("{text} {name}:{value}")
        })
    };
    Some(match *settings.get("type")? {
        "enum" => {
            let words = settings.get("enum")?.split('|');
            let words: BTreeSet<_> = words.filter(|word| !word.is_empty()).collect();
            words.into_iter().collect::<Vec<_>>().join(" ")
        }
        "integer" => format!("integer{}", limits(["min", "max"])),
        // A reply shows no limits for this one.
        "Integer" => "Integer".into(),
        "unsigned_integer" => format!("unsigned integer{}", limits(["min", "max"])),
        "string" => format!("string{}", limits(["min-len", "max-len"])),
        "ipaddress" => "IP address".into(),
        "ipaddress_mgmt" => "management address".into(),
        "port_list" => "port_list".into(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_describes_only_the_next_variable() {
        let text = "# Header\n#----\n#\n#  One and\n#  only.\n#\n[Lab.One]\ndefault=a=b\n\n# Section\n\n# Two.\n\n[Lab.Two]\ntype=enum\nenum=|b|a|\n[Lab.Three]\n";
        let found = entries(text);
        let comments: Vec<_> = found.iter().map(|e| (&*e.name, &*e.comment)).collect();
        assert_eq!(
            comments,
            [
                ("lab.one", "One and only."),
                ("lab.two", "Two."),
                ("lab.three", "")
            ]
        );
        assert_eq!(found[0].settings["default"], "a=b");
        assert_eq!(range(&found[1].settings).as_deref(), Some("a b"));
        assert_eq!(range(&found[2].settings), None);
    }

    #[test]
    fn a_variable_shows_quotes_without_a_backslash() {
        let listing = "sys db lab.text {\n    value \"a \"b\" c\\d {e} \"f\"\"\n    value-range \"string\"\n}\n";
        let text = "sys db lab.text {\n    value \"a \\\"b\\\" c\\\\d {e} \\\"f\\\"\"\n    value-range \"string\"\n}\n";
        assert_eq!(readable(listing), text);
        let other = "ltm node /P/a {\n    description \"a \\\"b\\\"\"\n}\nsys db lab.empty {\n    value \"\"\n}\n";
        assert_eq!(readable(other), other);
    }
}

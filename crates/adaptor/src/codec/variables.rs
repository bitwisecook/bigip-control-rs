// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The database variables in the `BigDB.dat` files of an archive.

use std::collections::{BTreeMap, BTreeSet};

use bigip_driver_archive::{ConfigSet, Scope};
use bigip_object::{Input, VariableValue};
use bigip_planner::variables::{KIND, VALUE};

use crate::variable::{
    DefinitionIssue, DefinitionIssueKind as Issue, DefinitionRange, DefinitionRealm,
    DefinitionType, Description, FileValue, MetadataField as Field, VariableDefinition,
    VariableDefinitions,
};

/// The fields that only a file gives.
pub(crate) const FROM_FILE: [&str; 2] = ["description", "realm"];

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

/// The description and the realm of each variable of a file of the defaults.
pub(crate) fn descriptions(text: &str) -> BTreeMap<String, Description> {
    let describe = |entry: Entry<'_>| {
        let realm = entry.settings.get("realm");
        let description = Description {
            realm: realm.map(|realm| realm.to_lowercase()),
            text: Some(entry.comment).filter(|text| !text.is_empty()),
        };
        (entry.name, description)
    };
    entries(text).into_iter().map(describe).collect()
}

/// One variable of a file.
struct Entry<'t> {
    /// The name in lower case, as the device shows it.
    name: String,
    settings: BTreeMap<&'t str, &'t str>,
    /// The comment immediately before it.
    comment: String,
}

/// A line recognised before either reader applies its admission rules.
enum Line<'t> {
    Comment(&'t str),
    Heading(&'t str),
    Setting(&'t str, &'t str),
    Blank,
    Other,
}

fn lex(line: &str) -> Line<'_> {
    if let Some(comment) = line.strip_prefix('#') {
        Line::Comment(comment.trim())
    } else if let Some(heading) = line.trim_end().strip_prefix('[') {
        Line::Heading(heading)
    } else if let Some((key, value)) = line.split_once('=') {
        Line::Setting(key.trim(), value)
    } else if line.trim().is_empty() {
        Line::Blank
    } else {
        Line::Other
    }
}

fn entries(text: &str) -> Vec<Entry<'_>> {
    let mut entries: Vec<Entry<'_>> = vec![];
    let mut comment: Vec<&str> = vec![];
    let mut ended = false;
    for line in text.lines() {
        let line = lex(line);
        if let Line::Comment(line) = line {
            // A blank line or a rule ends the comment about something else.
            if ended || line.starts_with("---") {
                comment.clear();
            }
            ended = false;
            comment.extend((!line.is_empty() && !line.starts_with("---")).then_some(line));
        } else if let Line::Heading(name) = line {
            entries.push(Entry {
                name: name.trim_end_matches(']').to_lowercase(),
                settings: BTreeMap::new(),
                comment: std::mem::take(&mut comment).join(" "),
            });
        } else if let Line::Setting(name, value) = line {
            if let Some(entry) = entries.last_mut() {
                entry.settings.insert(name, value);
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
    fn shared_spelling_keeps_each_readers_admission_rules() {
        let text = concat!(
            "# heading = not a setting\r\n",
            "[Lab.Legacy]] \t\r\n",
            "type=string\r\n",
            " default =raw=value \t\r\n",
            "[Lab.Duplicate]\r\n",
            "type=integer\r\n",
            "default=1\r\n",
            "default=2\r\n",
            "[Lab.Redacted]\r\n",
            "type=string\r\n",
            "default=synthetic-redacted=sentinel\r\n",
        );
        let legacy = entries(text);
        assert_eq!(legacy[0].name, "lab.legacy");
        assert_eq!(legacy[0].comment, "heading = not a setting");
        assert_eq!(legacy[0].settings["default"], "raw=value \t");
        assert_eq!(legacy[1].settings["default"], "2");

        let strict = definitions(text.as_bytes());
        assert!(!strict.entries.contains_key("lab.legacy"));
        assert!(
            strict
                .issues
                .iter()
                .any(|issue| issue.line == 2 && issue.kind == Issue::Syntax)
        );
        assert_eq!(strict.entries["lab.duplicate"].default, Field::Invalid);
        assert_eq!(strict.entries["lab.redacted"].default, Field::Protected);
        assert!(!format!("{strict:?}").contains("synthetic-redacted=sentinel"));
    }
}

// Definition admission stays separate from the legacy archive projection.
const METADATA_LIMIT: usize = 8 * 1024 * 1024;
const ENTRY_LIMIT: usize = 16_384;
const LINE_LIMIT: usize = 64 * 1024;
const FIELD_LIMIT: usize = 64;
const ISSUE_LIMIT: usize = 4096;

struct DefinitionEntry<'a> {
    line: usize,
    name: &'a str,
    settings: BTreeMap<&'a str, &'a str>,
    duplicates: BTreeSet<&'a str>,
    comment: bool,
    field_count: usize,
    unsupported: bool,
}

fn issue(report: &mut VariableDefinitions, line: usize, kind: Issue) {
    if report.issues.len() < ISSUE_LIMIT {
        report.issues.push(DefinitionIssue { line, kind });
    } else if report.issues.len() == ISSUE_LIMIT {
        report.issues.push(DefinitionIssue {
            line: 0,
            kind: Issue::Limit,
        });
    }
}

/// Read the definition facts without looking up a device or retaining its
/// input text. A malformed entry cannot supply an unambiguous lookup.
pub(crate) fn definitions(bytes: &[u8]) -> VariableDefinitions {
    let mut report = VariableDefinitions::default();
    if bytes.len() > METADATA_LIMIT {
        issue(&mut report, 0, Issue::Limit);
        return report;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        issue(&mut report, 0, Issue::Encoding);
        return report;
    };
    let mut current: Option<DefinitionEntry<'_>> = None;
    let mut comment = false;
    let mut ended = false;
    let mut count = 0;
    let mut seen = BTreeSet::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        if line.len() > LINE_LIMIT {
            issue(&mut report, number, Issue::Limit);
            current = None;
            continue;
        }
        let line = lex(line);
        if let Line::Comment(content) = line {
            if ended || content.starts_with("---") {
                comment = false;
            }
            ended = false;
            comment |= !content.is_empty() && !content.starts_with("---");
            continue;
        }
        if let Line::Heading(heading) = line {
            if let Some(entry) = current.take() {
                finish(&entry, &mut report);
            }
            count += 1;
            if count > ENTRY_LIMIT {
                issue(&mut report, number, Issue::Limit);
                break;
            }
            let name = heading.strip_suffix(']');
            if let Some(name) = name.filter(|name| valid_definition_name(name)) {
                let key = name.to_ascii_lowercase();
                // Count every valid heading, even when its body is malformed.
                if !seen.insert(key.clone()) {
                    report.entries.remove(&key);
                    report.ambiguous.insert(key);
                    issue(&mut report, number, Issue::DuplicateName);
                }
                current = Some(DefinitionEntry {
                    line: number,
                    name,
                    settings: BTreeMap::new(),
                    duplicates: BTreeSet::new(),
                    comment,
                    field_count: 0,
                    unsupported: false,
                });
            } else {
                issue(&mut report, number, Issue::Syntax);
            }
            comment = false;
        } else if let Line::Blank = line {
            ended = true;
        } else if let Line::Setting(key, value) = line {
            let Some(entry) = &mut current else {
                issue(&mut report, number, Issue::Syntax);
                continue;
            };
            entry.field_count += 1;
            if entry.field_count > FIELD_LIMIT {
                issue(&mut report, number, Issue::Limit);
                current = None;
                continue;
            }
            if !matches!(
                key,
                "type" | "enum" | "min" | "max" | "default" | "value" | "scf_config" | "realm"
            ) {
                entry.unsupported = true;
                issue(&mut report, number, Issue::Unsupported);
                continue;
            }
            if entry.settings.contains_key(key) {
                entry.duplicates.insert(key);
                issue(&mut report, number, Issue::DuplicateField);
            } else {
                entry.settings.insert(key, value);
            }
        } else {
            issue(&mut report, number, Issue::Syntax);
            current = None;
        }
    }
    if let Some(entry) = current {
        finish(&entry, &mut report);
    }
    report
}

fn valid_definition_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

impl DefinitionEntry<'_> {
    fn field(&self, name: &str) -> Field<&str> {
        if self.duplicates.contains(name) {
            Field::Invalid
        } else {
            self.settings
                .get(name)
                .map_or(Field::Missing, |value| Field::Known(*value))
        }
    }

    fn kind(&self) -> Field<DefinitionType> {
        use DefinitionType as T;
        match self.field("type") {
            Field::Known("enum") => Field::Known(T::Enum),
            Field::Known("integer") => Field::Known(T::Integer),
            Field::Known("Integer") => Field::Known(T::CapitalInteger),
            Field::Known("unsigned_integer") => Field::Known(T::UnsignedInteger),
            Field::Known("string") => Field::Known(T::String),
            Field::Known("ipaddress") => Field::Known(T::IpAddress),
            Field::Known("ipaddress_mgmt") => Field::Known(T::ManagementAddress),
            Field::Known("port_list") => Field::Known(T::PortList),
            Field::Known(_) => Field::Unsupported,
            Field::Invalid => Field::Invalid,
            _ => Field::Missing,
        }
    }

    fn bound<T: std::str::FromStr>(&self, name: &str) -> Result<Option<T>, ()> {
        match self.field(name) {
            Field::Missing => Ok(None),
            Field::Known(value) => value.parse().map(Some).map_err(|_| ()),
            _ => Err(()),
        }
    }

    fn constraints(&self, kind: &Field<DefinitionType>) -> Field<DefinitionRange> {
        use DefinitionRange as R;
        use DefinitionType as T;
        let Field::Known(kind) = kind else {
            return match kind {
                Field::Missing => Field::Missing,
                Field::Invalid => Field::Invalid,
                _ => Field::Unsupported,
            };
        };
        // An unknown attribute or an inapplicable constraint is not proof
        // that the remaining recognised constraints describe the whole rule.
        let permits_bounds = matches!(
            kind,
            T::Integer | T::CapitalInteger | T::UnsignedInteger | T::String
        );
        if self.unsupported
            || (!permits_bounds
                && (self.settings.contains_key("min") || self.settings.contains_key("max")))
            || (*kind != T::Enum && self.settings.contains_key("enum"))
        {
            return Field::Unsupported;
        }
        let integer = |signed| {
            let (Ok(min), Ok(max)) = (self.bound::<i128>("min"), self.bound::<i128>("max")) else {
                return Field::Invalid;
            };
            let low = if signed { i128::from(i64::MIN) } else { 0 };
            let high = if signed {
                i128::from(i64::MAX)
            } else {
                i128::from(u64::MAX)
            };
            if min.is_some_and(|n| n < low || n > high)
                || max.is_some_and(|n| n < low || n > high)
                || matches!((min, max), (Some(a), Some(b)) if a > b)
            {
                return Field::Invalid;
            }
            Field::Known(R::Integer { signed, min, max })
        };
        match kind {
            T::Enum => match self.field("enum") {
                Field::Known(words) => {
                    // The surrounding pipes delimit the native enum. An empty
                    // member within them leaves the constraint ambiguous.
                    let words = words.strip_prefix('|').unwrap_or(words);
                    let words = words.strip_suffix('|').unwrap_or(words);
                    let words: Vec<_> = words.split('|').collect();
                    let unique: BTreeSet<_> =
                        words.iter().map(|word| word.to_ascii_lowercase()).collect();
                    if unique.len() != words.len()
                        || words
                            .iter()
                            .any(|word| word.is_empty() || word.contains(char::is_whitespace))
                    {
                        Field::Invalid
                    } else {
                        Field::Known(R::Words(words.into_iter().map(Into::into).collect()))
                    }
                }
                Field::Missing => Field::Missing,
                _ => Field::Invalid,
            },
            T::Integer | T::CapitalInteger => integer(true),
            T::UnsignedInteger => integer(false),
            T::String => {
                let (Ok(min), Ok(max)) = (self.bound::<u64>("min"), self.bound::<u64>("max"))
                else {
                    return Field::Invalid;
                };
                if matches!((min, max), (Some(a), Some(b)) if a > b) {
                    Field::Invalid
                } else {
                    Field::Known(R::Text { min, max })
                }
            }
            T::IpAddress => Field::Known(R::Address { management: false }),
            T::ManagementAddress => Field::Known(R::Address { management: true }),
            T::PortList => Field::Known(R::Ports),
        }
    }
}

fn finish(entry: &DefinitionEntry<'_>, report: &mut VariableDefinitions) {
    let key = entry.name.to_ascii_lowercase();
    if report.ambiguous.contains(&key) {
        return;
    }
    let kind = entry.kind();
    let range = entry.constraints(&kind);
    let text = match kind {
        // An unverified enum can contain arbitrary strings too. Be more
        // conservative here than the legacy typed observation.
        Field::Known(DefinitionType::String | DefinitionType::Enum) => Some(true),
        Field::Known(_) => Some(false),
        _ => None,
    };
    let protected = bigip_call::secret::is_secret_variable(&key, text);
    // Never return arbitrary default text, even when a name is not recognised
    // as a secret. The first report has no proved acquisition or classification.
    let default = match entry.field("default") {
        Field::Missing => Field::Missing,
        Field::Invalid => Field::Invalid,
        Field::Known(_) if protected => Field::Protected,
        Field::Known("<null>") => Field::Known(VariableValue::Unset),
        Field::Known(value) => match &range {
            Field::Known(range) => {
                let typed = range.value_range().value(value);
                match typed {
                    VariableValue::Outside(_) => Field::Invalid,
                    VariableValue::Text(_) if !value.is_empty() => Field::Protected,
                    VariableValue::Ports(_) => Field::Protected,
                    _ => Field::Known(typed),
                }
            }
            Field::Invalid => Field::Invalid,
            _ => Field::Unsupported,
        },
        _ => Field::Unsupported,
    };
    let file_value = match entry.field("value") {
        Field::Missing => FileValue::Omitted,
        Field::Known(_) if protected => FileValue::Protected,
        Field::Known("") => FileValue::Empty,
        Field::Known("<null>") => FileValue::Unset,
        Field::Known(_) => FileValue::Present,
        _ => FileValue::Invalid,
    };
    let scf_config = match entry.field("scf_config") {
        Field::Known("true") => Field::Known(true),
        Field::Known("false") => Field::Known(false),
        Field::Missing => Field::Missing,
        _ => Field::Invalid,
    };
    let realm = match entry.field("realm") {
        Field::Known(text) => match text.to_ascii_lowercase().as_str() {
            "common" => Field::Known(DefinitionRealm::Common),
            "local" => Field::Known(DefinitionRealm::Local),
            "private_internal" => Field::Known(DefinitionRealm::PrivateInternal),
            "private_local" => Field::Known(DefinitionRealm::PrivateLocal),
            _ => Field::Unsupported,
        },
        Field::Missing => Field::Missing,
        _ => Field::Invalid,
    };
    if matches!(kind, Field::Unsupported)
        || matches!(range, Field::Unsupported)
        || matches!(realm, Field::Unsupported)
    {
        issue(report, entry.line, Issue::Unsupported);
    }
    if matches!(kind, Field::Invalid)
        || matches!(range, Field::Invalid)
        || matches!(default, Field::Invalid)
        || matches!(scf_config, Field::Invalid)
        || matches!(realm, Field::Invalid)
    {
        issue(report, entry.line, Issue::InvalidField);
    }
    let range = if protected && matches!(range, Field::Known(DefinitionRange::Words(_))) {
        Field::Protected
    } else {
        range
    };
    report.entries.insert(
        key.clone(),
        VariableDefinition {
            key,
            file_name: entry.name.to_owned(),
            kind,
            range,
            default,
            file_value,
            scf_config,
            realm,
            description: if entry.comment {
                Field::Protected
            } else {
                Field::Missing
            },
        },
    );
}

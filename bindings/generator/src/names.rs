// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The name of each item in each language.

use std::borrow::Cow;

/// A language with generated classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Language {
    /// Python.
    Python,
    /// Ruby.
    Ruby,
    /// JavaScript and TypeScript.
    JavaScript,
    /// Tcl.
    Tcl,
    /// Go.
    Go,
    /// Java.
    Java,
    /// Kotlin.
    Kotlin,
    /// Swift.
    Swift,
    /// Rust.
    Rust,
    /// C++.
    Cpp,
    /// C.
    C,
}

impl Language {
    /// Every language.
    pub const ALL: [Self; 11] = [
        Self::Python,
        Self::Ruby,
        Self::JavaScript,
        Self::Tcl,
        Self::Go,
        Self::Java,
        Self::Kotlin,
        Self::Swift,
        Self::Rust,
        Self::Cpp,
        Self::C,
    ];

    /// The name on the command line of the generator.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Python => "python",
            Self::Ruby => "ruby",
            Self::JavaScript => "js",
            Self::Tcl => "tcl",
            Self::Go => "go",
            Self::Java => "java",
            Self::Kotlin => "kotlin",
            Self::Swift => "swift",
            Self::Rust => "rust",
            Self::Cpp => "cpp",
            Self::C => "c",
        }
    }

    /// The language of a name on the command line.
    #[must_use]
    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.as_str() == name)
    }

    /// True if every class of every module is in one scope: Go has one
    /// package, and C has one global name space.
    #[must_use]
    pub const fn one_scope(self) -> bool {
        matches!(self, Self::Go | Self::C)
    }

    const fn case(self) -> Case {
        match self {
            Self::Python | Self::Ruby | Self::Tcl | Self::Rust | Self::Cpp | Self::C => Case::Snake,
            Self::JavaScript | Self::Java | Self::Kotlin | Self::Swift => Case::Camel,
            Self::Go => Case::Pascal,
        }
    }
}

#[derive(Clone, Copy)]
enum Case {
    Snake,
    Camel,
    Pascal,
}

/// The words of a catalogue name: `default-pool` and `ltm/monitor/http` give
/// `default`, `pool` and `ltm`, `monitor`, `http`.
fn words(name: &str) -> impl Iterator<Item = String> + '_ {
    name.split(['-', '/', '_', '.', ':', ' '])
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn cased(case: Case, name: &str) -> String {
    let mut out = String::new();
    for (index, word) in words(name).enumerate() {
        match case {
            Case::Snake => {
                if index > 0 {
                    out.push('_');
                }
                out.push_str(&word);
            }
            Case::Camel if index == 0 => out.push_str(&word),
            Case::Camel | Case::Pascal => out.push_str(&capital(&word)),
        }
    }
    // An identifier cannot start with a digit.
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(
            0,
            if matches!(case, Case::Pascal) {
                'N'
            } else {
                'n'
            },
        );
    }
    out
}

pub(crate) fn pascal(name: &str) -> String {
    cased(Case::Pascal, name)
}

pub(crate) fn snake(name: &str) -> String {
    cased(Case::Snake, name)
}

/// The abbreviations that a Go name has in one case, as the Go linters ask:
/// `ltm/profile/client-ssl` gives `LTMProfileClientSSL`.
const INITIALISMS: &[&str] = &[
    "aaa", "aaaa", "ack", "acl", "api", "apm", "arp", "asm", "bgp", "ca", "cgnat", "cidr", "cli",
    "cname", "cpu", "crl", "csrf", "css", "db", "dhcp", "dns", "dnssec", "dsa", "ecdsa", "eof",
    "fips", "ftp", "gre", "gtm", "gui", "html", "http", "https", "icap", "icmp", "id", "igmp",
    "imap", "ip", "json", "jwt", "ldap", "lsn", "ltm", "mac", "mime", "mptcp", "mss", "mtu", "mx",
    "naptr", "nat", "nntp", "ntp", "oam", "ocsp", "oid", "pem", "pki", "ppp", "pptp", "ptr", "qps",
    "ram", "rpc", "rsa", "rst", "rtp", "rtsp", "rtt", "saml", "sctp", "sip", "sla", "smb", "smtp",
    "snat", "sni", "snmp", "soa", "sql", "srv", "ssh", "ssl", "sso", "ssrf", "svcb", "syn", "tcp",
    "tftp", "tls", "tmm", "tsig", "ttl", "udp", "ui", "uid", "uri", "url", "utc", "uuid", "vlan",
    "vm", "vpn", "vxlan", "waf", "wmi", "xff", "xml", "xss",
];

/// A Go name of a class, a field or a word.
pub(crate) fn go(name: &str) -> String {
    let mut out = String::new();
    for word in words(name) {
        let one = word
            .strip_suffix('s')
            .filter(|one| INITIALISMS.contains(one));
        if INITIALISMS.contains(&&*word) {
            out.push_str(&word.to_uppercase());
        } else if let Some(one) = one {
            out.push_str(&one.to_uppercase());
            out.push('s');
        } else {
            out.push_str(&capital(&word));
        }
    }
    // An identifier cannot start with a digit.
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'N');
    }
    out
}

/// The kind without its module: `ltm/pool` gives `pool`, and `cli` gives
/// `cli`.
fn local(kind: &str) -> &str {
    kind.split_once('/').map_or(kind, |(_, rest)| rest)
}

/// True if a class name is the name of a type of the runtime of a language.
fn runtime(language: Language, name: &str) -> bool {
    const COMMON: &[&str] = &[
        "Adaptor",
        "AsyncAdaptor",
        "Device",
        "View",
        "Key",
        "Transaction",
        "Run",
        "Outcome",
        "Preview",
        "Observation",
        "Profile",
        "Providers",
        "Pending",
        "Field",
        "FieldState",
        "Value",
        "Change",
        "Estate",
        "Stage",
        "Link",
        "Error",
        "Kind",
    ];
    const JAVA: &[&str] = &[
        "Object",
        "String",
        "Class",
        "Integer",
        "Long",
        "Boolean",
        "Record",
        "Enum",
        "Void",
        "Thread",
        "System",
        "Override",
        "Optional",
        "List",
        "Map",
        "Set",
        "Connection",
    ];
    const KOTLIN: &[&str] = &[
        "Any",
        "Unit",
        "Nothing",
        "String",
        "Int",
        "Long",
        "Boolean",
        "Connection",
    ];
    const SWIFT: &[&str] = &[
        "Type", "Protocol", "Self", "String", "Int", "Bool", "Optional",
    ];
    // `Self` is a keyword of Rust, and `net/self` would take it.
    const RUST: &[&str] = &["Self"];
    let own: &[&str] = match language {
        Language::Java => JAVA,
        Language::Kotlin => KOTLIN,
        Language::Swift => SWIFT,
        Language::Rust => RUST,
        _ => &[],
    };
    COMMON.contains(&name) || own.contains(&name)
}

/// The members of a generated class. A field with one of these names, without
/// case and `_`, gets a suffix. The names are in snake case, and take the case of each language.
const MEMBERS: &[&str] = &[
    "kind",
    "name",
    "parent",
    "observation",
    "view",
    "fields",
    "parts",
    "access",
    "field_state",
    "links",
    "used_by",
    "matches",
];

/// The member that names an object. A certificate entry has a field `key`, and
/// `entry.key` must be that key, so the member has another name.
const fn reference(language: Language) -> &'static str {
    match language {
        // `ref` is a reserved word.
        Language::Rust => "object_ref",
        Language::JavaScript
        | Language::Python
        | Language::Go
        | Language::Java
        | Language::Kotlin
        | Language::Swift
        | Language::Ruby
        | Language::Tcl
        | Language::Cpp => "ref",
        Language::C => "key",
    }
}

/// Members that a language gives every object, which a field must not hide.
/// Names with a leading `_`, such as `__proto__` or `__class__`, are not here:
/// no name of a field starts with `_`, and the fold would match `proto` or
/// `class`.
fn language_members(language: Language) -> &'static [&'static str] {
    match language {
        Language::JavaScript => &[
            "constructor",
            "prototype",
            "toString",
            "valueOf",
            "toJSON",
            "then",
        ],
        Language::Ruby => &[
            "class",
            "hash",
            "send",
            "object_id",
            "method",
            "freeze",
            "dup",
            "word",
        ],
        Language::Java => &[
            "hashCode", "equals", "toString", "getClass", "wait", "notify",
        ],
        Language::Kotlin => &["hashCode", "equals", "toString"],
        Language::Swift => &["hash", "self"],
        // The class methods of the runtime base in `bigip_control.model._kinds`.
        Language::Python => &["mro"],
        // The methods of `object` in the Go package `objects`.
        Language::Go => &["String", "NativeKey"],
        // The base in `bigip/model/kinds.hpp`.
        Language::Cpp => &["as", "is", "named", "edit"],
        // The base in `model/kinds.tcl`, and the methods of every TclOO object.
        Language::Tcl => &[
            "names", "to_dict", "own", "destroy", "eval", "unknown", "variable", "varname",
        ],
        _ => &[],
    }
}

/// The reserved words of a language, which get the suffix `_`.
#[expect(clippy::too_many_lines, reason = "one list of words for each language")]
fn reserved(language: Language) -> &'static [&'static str] {
    match language {
        Language::Python => &[
            "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
            "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in",
            "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
            "with", "yield",
        ],
        Language::Ruby => &[
            "alias", "and", "begin", "break", "case", "class", "def", "defined", "do", "else",
            "elsif", "end", "ensure", "false", "for", "if", "in", "module", "next", "nil", "not",
            "or", "redo", "rescue", "retry", "return", "self", "super", "then", "true", "undef",
            "unless", "until", "when", "while", "yield",
        ],
        Language::Java => &[
            "abstract",
            "assert",
            "boolean",
            "break",
            "byte",
            "case",
            "catch",
            "char",
            "class",
            "const",
            "continue",
            "default",
            "do",
            "double",
            "else",
            "enum",
            "extends",
            "final",
            "finally",
            "float",
            "for",
            "goto",
            "if",
            "implements",
            "import",
            "instanceof",
            "int",
            "interface",
            "long",
            "native",
            "new",
            "package",
            "private",
            "protected",
            "public",
            "return",
            "short",
            "static",
            "strictfp",
            "super",
            "switch",
            "synchronized",
            "this",
            "throw",
            "throws",
            "transient",
            "try",
            "void",
            "volatile",
            "while",
            "var",
            "record",
            "yield",
            "true",
            "false",
            "null",
        ],
        Language::Kotlin => &[
            "as",
            "break",
            "class",
            "continue",
            "do",
            "else",
            "false",
            "for",
            "fun",
            "if",
            "in",
            "interface",
            "is",
            "null",
            "object",
            "package",
            "return",
            "super",
            "this",
            "throw",
            "true",
            "try",
            "typealias",
            "typeof",
            "val",
            "var",
            "when",
            "while",
        ],
        Language::Swift => &[
            "associatedtype",
            "class",
            "deinit",
            "enum",
            "extension",
            "fileprivate",
            "func",
            "import",
            "init",
            "inout",
            "internal",
            "let",
            "open",
            "operator",
            "private",
            "protocol",
            "public",
            "rethrows",
            "static",
            "struct",
            "subscript",
            "typealias",
            "var",
            "break",
            "case",
            "continue",
            "default",
            "defer",
            "do",
            "else",
            "fallthrough",
            "for",
            "guard",
            "if",
            "in",
            "repeat",
            "return",
            "switch",
            "where",
            "while",
            "as",
            "any",
            "catch",
            "false",
            "is",
            "nil",
            "super",
            "throw",
            "throws",
            "true",
            "try",
        ],
        Language::Rust => &[
            "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn",
            "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
            "return", "self", "static", "struct", "super", "trait", "true", "type", "unsafe",
            "use", "where", "while", "async", "await", "dyn", "abstract", "become", "box", "do",
            "final", "macro", "override", "priv", "typeof", "unsized", "virtual", "yield", "try",
        ],
        Language::Cpp => &[
            "alignas",
            "alignof",
            "and",
            "asm",
            "auto",
            "bool",
            "break",
            "case",
            "catch",
            "char",
            "char8_t",
            "class",
            "co_await",
            "co_return",
            "co_yield",
            "concept",
            "const",
            "consteval",
            "constexpr",
            "constinit",
            "continue",
            "decltype",
            "default",
            "delete",
            "do",
            "double",
            "else",
            "enum",
            "explicit",
            "export",
            "extern",
            "false",
            "float",
            "for",
            "friend",
            "goto",
            "if",
            "inline",
            "int",
            "long",
            "mutable",
            "namespace",
            "new",
            "noexcept",
            "not",
            "nullptr",
            "operator",
            "or",
            "private",
            "protected",
            "public",
            "register",
            "requires",
            "return",
            "short",
            "signed",
            "sizeof",
            "static",
            "struct",
            "switch",
            "template",
            "this",
            "throw",
            "true",
            "try",
            "typedef",
            "typeid",
            "typename",
            "union",
            "unsigned",
            "using",
            "virtual",
            "void",
            "volatile",
            "while",
            "xor",
        ],
        Language::JavaScript | Language::Tcl | Language::Go | Language::C => &[],
    }
}

/// The name of a constant. `UNRECOGNISED` is the constant of an unknown word.
pub(crate) fn constant(word: &str) -> String {
    let name = cased(Case::Snake, word).to_uppercase();
    if name == "UNRECOGNISED" {
        format!("{name}_WORD")
    } else {
        name
    }
}

/// The name of a class.
pub(crate) fn class(language: Language, kind: &str) -> String {
    let name = match language {
        Language::Go => go(kind),
        Language::C => format!("bigip_{}", cased(Case::Snake, kind)),
        _ => pascal(local(kind)),
    };
    if runtime(language, &name) {
        format!("{name}Object")
    } else {
        name
    }
}

/// A path with its last word in the singular, if the word is a plural.
pub(crate) fn singular(path: &str) -> Cow<'_, str> {
    let (rest, one) = if let Some(rest) = path.strip_suffix("ies") {
        (rest, "y")
    } else if ["sses", "uses", "xes"]
        .iter()
        .any(|end| path.ends_with(end))
    {
        (&path[..path.len() - 2], "")
    } else if ["ss", "us", "is", "ics", "settings", "options", "dns"]
        .iter()
        .any(|end| path.ends_with(end))
    {
        (path, "")
    } else {
        (path.strip_suffix('s').unwrap_or(path), "")
    };
    match one {
        "" => Cow::Borrowed(rest),
        _ => Cow::Owned(format!("{rest}{one}")),
    }
}

/// The name of a module.
pub(crate) fn module(language: Language, module: &str) -> String {
    match language {
        // A namespace with one of these names would hide the `Task` of Swift or
        // the transaction of the adaptor in each file that imports the model.
        Language::Swift if ["task", "transaction"].contains(&module) => {
            format!("{}Module", pascal(module))
        }
        Language::Ruby | Language::Swift => pascal(module),
        Language::JavaScript => cased(Case::Camel, module),
        // A Java or Kotlin package is in lower case, without `_`.
        Language::Java | Language::Kotlin => words(module).collect(),
        _ => cased(Case::Snake, module),
    }
}

/// The name of a field.
pub(crate) fn field(language: Language, id: &str) -> String {
    let name = match language {
        Language::Go => go(id),
        _ => cased(language.case(), id),
    };
    // A field takes the suffix when it is the same as a member without case
    // and `_`, as the conflict check compares them: `proto` and `__proto__`.
    let folded = crate::fold(&name);
    if members(language).iter().any(|m| crate::fold(m) == folded) {
        return match language.case() {
            Case::Snake => format!("{name}_value"),
            Case::Camel | Case::Pascal => format!("{name}Value"),
        };
    }
    if reserved(language).contains(&name.to_lowercase().as_str()) {
        return format!("{name}_");
    }
    name
}

/// The words of a name in a document, with `-` between them: `allowSNATEnabled`
/// gives `allow-snat-enabled`.
pub(crate) fn hyphenated(id: &str) -> String {
    let id: Vec<char> = id.replace("iRule", "Irule").chars().collect();
    let mut words = String::new();
    for (at, &c) in id.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| id[at]);
        let after = id.get(at + 1).is_some_and(char::is_ascii_lowercase);
        let starts = |before: char| !before.is_ascii_uppercase() || after;
        if c.is_ascii_uppercase() && before.is_some_and(starts) {
            words.push('-');
        }
        words.push(if c.is_ascii_alphanumeric() { c } else { '-' });
    }
    words
}

/// The name of a property of a document. A language with names in camel case
/// keeps the name that the document has.
pub(crate) fn document_member(language: Language, id: &str) -> String {
    let is_camel = id.starts_with(|c: char| c.is_ascii_lowercase())
        && id.chars().all(|c| c.is_ascii_alphanumeric());
    let name = match (language, language.case()) {
        (Language::Go, _) => go(&hyphenated(id)),
        (_, Case::Camel) if is_camel => id.to_owned(),
        (_, case) => cased(case, &hyphenated(id)),
    };
    // Each class has the place of its block as `node`.
    let taken = name.eq_ignore_ascii_case("node")
        || (language == Language::Ruby && name == "methods")
        || language_members(language).contains(&&*name)
        || reserved(language).contains(&&*name);
    if taken { format!("{name}_") } else { name }
}

/// The members of a generated class, in the case of the language.
pub(crate) fn members(language: Language) -> Vec<String> {
    // A field of C has the prefix `get_`, so it hides nothing.
    if language == Language::C {
        return Vec::new();
    }
    MEMBERS
        .iter()
        .chain([&reference(language)])
        .map(|m| cased(language.case(), m))
        .chain(language_members(language).iter().map(|m| (*m).to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::constant;

    #[test]
    fn a_word_does_not_take_the_name_of_an_unknown_word() {
        assert_eq!(constant("round-robin"), "ROUND_ROBIN");
        assert_eq!(constant("unrecognised"), "UNRECOGNISED_WORD");
    }
}

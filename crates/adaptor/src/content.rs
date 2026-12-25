// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Content forms: how a text field with line breaks goes to the device, and
//! the text that a readback compares.
//!
//! The model part of the catalogue gives the form of each text field, and the
//! tmsh and REST parts give the way to send each form.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use bigip_call::{Advice, Class, Problem};
use bigip_object::catalogue::{Catalogue, Part, Record};
use bigip_object::{Kind, Value};
use bigip_planner::{Change, Operation, policy_text};

/// The form of a text field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentForm {
    /// One line.
    Line,
    /// Text with line breaks, such as a description.
    Text,
    /// A script body, such as an iRule.
    Script,
    /// The content of a file, which goes through a file transfer.
    File,
    /// A field without evidence.
    Unknown,
}

impl ContentForm {
    /// The name in the catalogue.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::Text => "text",
            Self::Script => "script",
            Self::File => "file",
            Self::Unknown => "unknown",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Self::Line, Self::Text, Self::Script, Self::File]
            .into_iter()
            .find(|form| form.as_str() == name)
    }
}

/// Whether a tmsh path carries a form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carry {
    /// As it is.
    Yes,
    /// Only as a value in `"..."`.
    Quoted,
    /// No.
    No,
}

/// The change that the device makes to the text of a form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Normalise {
    /// None: the readback is exact.
    None,
    /// Line ends, the indent of the first line and the blank lines at the
    /// end.
    Script,
}

/// The ways that tmsh can send a form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TmshPaths {
    /// An exec command.
    pub exec: Carry,
    /// tmsh input, line by line.
    pub input: bool,
    /// `load sys config merge from-terminal`, as input.
    pub merge: bool,
    /// What the device changes.
    pub normalise: Normalise,
}

/// The content part of the catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Content {
    fields: BTreeMap<Box<str>, ContentForm>,
    /// The fields that keep a double quote with a backslash before it, which
    /// both codecs write.
    quotes: BTreeSet<Box<str>>,
    tmsh: BTreeMap<ContentForm, TmshPaths>,
    rest: BTreeMap<ContentForm, bool>,
}

fn bad(record: &Record, what: &str) -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.catalogue.content",
        format!("{} {}: {what}", record.record, record.id),
    )
}

impl Content {
    /// Reads the content records of a catalogue.
    ///
    /// # Errors
    /// `invalid` for a record with a fact that is not of its form.
    pub fn read(catalogue: &Catalogue) -> Result<Self, Problem> {
        let mut content = Self::default();
        for record in catalogue.records_of(Part::Model, "content") {
            let form = record
                .get("form")
                .and_then(ContentForm::named)
                .ok_or_else(|| bad(record, "form"))?;
            content.fields.insert(record.id.clone(), form);
            if record.get("quotes") == Some("yes") {
                content.quotes.insert(record.id.clone());
            }
        }
        for record in catalogue.records_of(Part::Tmsh, "content-form") {
            let form = ContentForm::named(&record.id).ok_or_else(|| bad(record, "the ID"))?;
            let yes = |name: &str| match record.get(name) {
                Some("yes") => Ok(true),
                Some("no") => Ok(false),
                _ => Err(bad(record, name)),
            };
            let paths = TmshPaths {
                exec: match record.get("exec") {
                    Some("yes") => Carry::Yes,
                    Some("quoted") => Carry::Quoted,
                    Some("no") => Carry::No,
                    _ => return Err(bad(record, "exec")),
                },
                input: yes("input")?,
                merge: yes("merge")?,
                normalise: match record.get("normalise") {
                    Some("none") => Normalise::None,
                    Some("script") => Normalise::Script,
                    _ => return Err(bad(record, "normalise")),
                },
            };
            content.tmsh.insert(form, paths);
        }
        for record in catalogue.records_of(Part::Rest, "content-form") {
            let form = ContentForm::named(&record.id).ok_or_else(|| bad(record, "the ID"))?;
            let json = match record.get("json") {
                Some("yes") => true,
                Some("no") => false,
                _ => return Err(bad(record, "json")),
            };
            content.rest.insert(form, json);
        }
        Ok(content)
    }

    /// The form of a field of a kind, in the catalogue form: the record of
    /// the kind, then the record of every kind, else `Unknown`.
    #[must_use]
    pub fn form(&self, kind: &str, field: &str) -> ContentForm {
        // The code of a kind with code, such as an iRule, is a script body.
        if field == crate::CODE {
            return ContentForm::Script;
        }
        self.fields
            .get(format!("{kind}#{field}").as_str())
            .or_else(|| self.fields.get(format!("*#{field}").as_str()))
            .copied()
            .unwrap_or(ContentForm::Unknown)
    }

    /// The ways that tmsh can send a form.
    #[must_use]
    pub fn tmsh(&self, form: ContentForm) -> Option<TmshPaths> {
        self.tmsh.get(&form).copied()
    }

    /// Whether a REST JSON string can carry a form.
    #[must_use]
    pub fn rest(&self, form: ContentForm) -> bool {
        self.rest.get(&form).copied().unwrap_or(false)
    }

    /// Checks a value of a field before any write. A value with a line break
    /// needs a field whose form permits it.
    ///
    /// # Errors
    /// `invalid`, code `bigip.content.form`, for a line break in a field of
    /// the form `Line` or `Unknown`, and code `bigip.content.quote` for a
    /// double quote in a field that is not a script body, and code
    /// `bigip.content.ascii` for an iRule with other text than ASCII; `unsupported`, code
    /// `bigip.content.file`, for the content of a file, which goes through a
    /// file transfer.
    pub fn check(&self, kind: &str, field: &str, value: &Value) -> Result<(), Problem> {
        // The device gets each value of this text by itself, and the codec gives
        // the reason for a text that does not read.
        if policy_text::is_policy_text(&Kind::new(kind), field)
            && let Value::Text(text) = value
        {
            let terms = policy_text::parse(field, text).unwrap_or_default();
            let mut values = terms
                .iter()
                .flat_map(|term| term.settings().values().flatten());
            return values.try_for_each(|value| {
                self.check_value(kind, field, &Value::Text(value.as_str().into()))
            });
        }
        self.check_value(kind, field, value)
    }

    fn check_value(&self, kind: &str, field: &str, value: &Value) -> Result<(), Problem> {
        let form = self.form(kind, field);
        if form == ContentForm::File {
            let mut problem = Problem::new(
                Class::Unsupported,
                "bigip.content.file",
                format!(
                    "{kind} field {field} is the content of a file: it goes through a file transfer"
                ),
            );
            problem.retry = Advice::Never;
            return Err(problem);
        }
        if let Some(problem) = not_ascii(kind, field, value) {
            return Err(problem);
        }
        // BIG-IP drops a double quote without a backslash before it, or ends
        // the value there, so the rest of the text can write another field.
        // The codecs write the backslash, but only a field with a lab result
        // is known to keep the quote then.
        let quoted = match value {
            Value::Text(text) => text.contains('"'),
            Value::List(items) => items
                .iter()
                .any(|item| matches!(item, Value::Text(text) if text.contains('"'))),
            _ => false,
        };
        // The text of a monitor keeps its backslashes, so it can hold a quote
        // with one before it.
        let verbatim = bigip_object::is_verbatim(&Kind::new(kind), field);
        let quoted = match value {
            Value::Text(text) if verbatim => !bigip_conf_tree::objects::is_quotable(text),
            _ => quoted,
        };
        // A database variable keeps its quotes: tmsh and REST both take one with a
        // backslash before it, which the codecs add.
        let quoted = quoted && !bigip_planner::variables::is_variable(&Kind::new(kind));
        // A declaration is a JSON document, which goes as the body. A block of a
        // profile goes as a JSON value.
        let document = field == crate::codec::declared::FIELD
            || crate::codec::blocks::is_json(&Kind::new(kind), field, value);
        // The WAF service gets each text as a JSON value, and keeps a quote.
        let document = document
            || crate::codec::asm::is_waf(&Kind::new(kind))
            || self.quotes.contains(format!("{kind}#{field}").as_str());
        if quoted && form != ContentForm::Script && field != crate::CODE && !document {
            if let Some(problem) = no_field(kind, field) {
                return Err(problem);
            }
            let message = if verbatim {
                "put a backslash before each double quote, and an even number of backslashes at the end"
            } else {
                "no lab result shows that BIG-IP keeps a double quote in this field"
            };
            let mut problem = Problem::new(
                Class::Invalid,
                "bigip.content.quote",
                format!("{kind} field {field}: {message}"),
            );
            problem.retry = Advice::Never;
            return Err(problem);
        }
        let broken = match value {
            Value::Text(text) => text.contains(['\n', '\r']),
            Value::List(items) => items
                .iter()
                .any(|item| matches!(item, Value::Text(text) if text.contains(['\n', '\r']))),
            _ => false,
        };
        if broken && matches!(form, ContentForm::Line | ContentForm::Unknown) {
            if let Some(problem) = no_field(kind, field) {
                return Err(problem);
            }
            let mut problem = Problem::new(
                Class::Invalid,
                "bigip.content.form",
                format!(
                    "{kind} field {field} has the form {}: the catalogue has no evidence that it keeps a line break",
                    form.as_str()
                ),
            );
            problem.retry = Advice::Never;
            return Err(problem);
        }
        Ok(())
    }

    /// Checks each value of an operation.
    ///
    /// # Errors
    /// As [`Self::check`].
    pub fn check_operation(&self, op: &Operation) -> Result<(), Problem> {
        let kind = op.target.kind.path();
        let marker = |field: &str| matches!(field, bigip_planner::iapps::OWNER | "appService");
        if op.field.as_deref().is_some_and(marker)
            || matches!(&op.change, Change::Create(fields) if fields.keys().any(|name| marker(name)))
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "an application-service ownership marker cannot be set by a native edit",
            ));
        }
        // Engine review metadata never goes in a native JSON body.
        let field = op.field.as_deref();
        if (kind == bigip_planner::baseline::onboarding::KIND
            && field == Some(bigip_planner::baseline::onboarding::SCOPE))
            || (kind == bigip_planner::iapps::SERVICE
                && matches!(
                    field,
                    Some(bigip_planner::iapps::REVIEW | bigip_planner::iapps::RECONFIGURE)
                ))
            || bigip_planner::as3::of_operation(op).is_some()
            || (field == Some(bigip_planner::iapps_lx::REVIEW)
                && bigip_planner::iapps_lx::creation_name(&op.target).is_some())
            || (kind == bigip_planner::baseline::software_boot::KIND
                && bigip_planner::baseline::software_boot::Switch::from_operations(
                    std::slice::from_ref(op),
                )
                .is_ok())
            || (kind == bigip_planner::baseline::software::KIND
                && bigip_planner::baseline::software::Install::from_operations(
                    std::slice::from_ref(op),
                )
                .is_ok())
            || bigip_planner::baseline::step::is_operation(op)
        {
            return Ok(());
        }
        match (&op.change, op.field.as_deref()) {
            (Change::Set(value), Some(field)) => self.check(&kind, field, value),
            (Change::Create(fields), _) => fields
                .iter()
                .try_for_each(|(field, value)| self.check(&kind, field, value)),
            _ => Ok(()),
        }
    }
}

/// The problem of an iRule with a character that is not ASCII. BIG-IP refuses it
/// in a comment, a string and braces, and its message does not name the cause
/// (LAB-36).
pub(crate) fn not_ascii(kind: &str, field: &str, value: &Value) -> Option<Problem> {
    let Value::Text(text) = value else {
        return None;
    };
    let source = [crate::CODE, "definition", "api-anonymous", "apiAnonymous"];
    if kind != "ltm/rule" || !source.contains(&field) {
        return None;
    }
    let (at, found) = text.char_indices().find(|(_, c)| !c.is_ascii())?;
    let line = text[..at].matches('\n').count() + 1;
    let mut problem = Problem::new(
        Class::Invalid,
        "bigip.content.ascii",
        format!(
            "line {line} of the iRule has {found:?} (U+{:04X}), and BIG-IP takes only ASCII text in an iRule, also in a comment",
            u32::from(found)
        ),
    );
    problem.retry = Advice::Never;
    Some(problem)
}

/// The content part of the catalogue of the adaptor.
///
/// # Panics
/// If the compiled catalogue has content records that do not read, which the
/// tests of the build prevent.
#[must_use]
pub fn content() -> &'static Content {
    static CONTENT: OnceLock<Content> = OnceLock::new();
    CONTENT.get_or_init(|| Content::read(crate::catalogue()).expect("the content records read"))
}

/// The text that a readback compares, after the change that the device
/// makes to the form.
#[must_use]
pub fn normalise(normalise: Normalise, text: &str) -> String {
    match normalise {
        Normalise::None => text.to_owned(),
        Normalise::Script => {
            let text = text.replace("\r\n", "\n");
            let text = text.trim_start_matches([' ', '\t']);
            let mut out = text.trim_end_matches(['\n', ' ', '\t']).to_owned();
            out.push('\n');
            out
        }
    }
}

/// The problem of a field that a script kind does not have, such as `source`
/// of an iRule. The limits of a value would hide it.
fn no_field(kind: &str, field: &str) -> Option<Problem> {
    let known = crate::schema().get(&bigip_object::Kind::new(kind))?;
    if known.code.is_none() || known.get(field).is_some() {
        return None;
    }
    let mut problem = Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        format!(
            "{kind} has no field {field}: its script is the field {}",
            crate::CODE
        ),
    );
    problem.retry = Advice::Never;
    Some(problem)
}

#[cfg(test)]
mod tests {
    use bigip_object::ObjectRef;

    use super::*;

    #[test]
    fn the_text_of_a_monitor_can_have_a_quote_with_a_backslash() {
        for (text, accepted) in [
            (r#"Host: \"a\"\r\n"#, true),
            (r"end\\", true),
            (r"end\", false),
            (r#"a\\"b"#, false),
        ] {
            let checked = content().check("ltm/monitor/http", "send", &Value::Text(text.into()));
            assert_eq!(checked.is_ok(), accepted, "{text}");
        }
    }

    #[test]
    fn a_double_quote_is_refused_except_in_a_script_body() {
        let content = content();
        let quoted = Value::Text("a \"b\" c".into());
        for (kind, field) in [
            ("ltm/snatpool", "description"),
            // Without the refusal, REST would store it without its quotation marks.
            ("security/protocol-inspection/signature", "sig"),
            ("ltm/monitor/http", "send"),
            ("ltm/monitor/http", "recv"),
            ("ltm/pool", "load-balancing-mode"),
        ] {
            let refused = content.check(kind, field, &quoted).unwrap_err();
            assert_eq!(refused.code, "bigip.content.quote", "{kind} {field}");
        }
        for value in ["when X {\"a\"}", "a\nb"] {
            let value = Value::Text(value.into());
            let refused = content.check("ltm/rule", "source", &value).unwrap_err();
            assert!(refused.message.contains("has no field source"), "{refused}");
        }
        let record = "ltm/data-group/internal/records";
        assert!(content.check(record, "data", &quoted).is_ok());
        for kind in ["security/firewall/policy", "security/firewall/policy/rules"] {
            assert!(content.check(kind, "description", &quoted).is_ok());
        }
        let list = Value::List(vec![Value::Text("x\"y".into())]);
        assert!(content.check("ltm/virtual", "rules", &list).is_err());
        assert!(content.check("ltm/rule", "definition", &quoted).is_ok());
        assert!(content.check("ltm/rule", crate::CODE, &quoted).is_ok());
        assert!(
            content
                .check("sys/icall/script", "definition", &quoted)
                .is_ok()
        );
        assert!(
            content
                .check(
                    "ltm/pool",
                    "description",
                    &Value::Text("a 'b' {c} $d \\ e".into())
                )
                .is_ok()
        );
    }

    #[test]
    fn the_catalogue_gives_the_form_of_each_tested_field() {
        let content = content();
        assert_eq!(content.form("ltm/rule", "definition"), ContentForm::Script);
        assert_eq!(
            content.form("sys/icall/script", "definition"),
            ContentForm::Script
        );
        assert_eq!(content.form("ltm/monitor/http", "send"), ContentForm::Text);
        assert_eq!(content.form("ltm/pool", "description"), ContentForm::Text);
        assert_eq!(
            content.form("ltm/pool", "load-balancing-mode"),
            ContentForm::Unknown
        );
        let script = content.tmsh(ContentForm::Script).unwrap();
        assert_eq!(script.exec, Carry::No);
        assert!(!script.input);
        assert!(script.merge);
        assert_eq!(content.tmsh(ContentForm::Text).unwrap().exec, Carry::Quoted);
        assert!(content.rest(ContentForm::Script));
        assert!(!content.rest(ContentForm::File));
    }

    #[test]
    fn a_line_break_needs_a_form_that_keeps_it() {
        let content = content();
        let broken = Value::Text("a\nb".into());
        assert!(content.check("ltm/pool", "description", &broken).is_ok());
        assert!(content.check("ltm/rule", "definition", &broken).is_ok());
        let refused = content
            .check("ltm/pool", "load-balancing-mode", &broken)
            .unwrap_err();
        assert_eq!(refused.code, "bigip.content.form");
        assert_eq!(refused.class, Class::Invalid);
        let one = Value::Text("round-robin".into());
        assert!(
            content
                .check("ltm/pool", "load-balancing-mode", &one)
                .is_ok()
        );
        let create = Operation {
            target: ObjectRef::new("ltm/pool", "/P/web"),
            field: None,
            change: Change::Create(BTreeMap::from([("monitor".into(), broken.clone())])),
            inverse: Change::Delete,
        };
        assert_eq!(
            content.check_operation(&create).unwrap_err().code,
            "bigip.content.form"
        );
    }

    #[test]
    fn an_irule_takes_only_ascii_text() {
        let check = |text: &str| content().check("ltm/rule", crate::CODE, &text.into());
        assert!(check("when HTTP_REQUEST {\n    # plain\n}").is_ok());
        let refused = check("when HTTP_REQUEST {\n    # Gr\u{fc}\u{df}e\n}").unwrap_err();
        assert_eq!(refused.code, "bigip.content.ascii");
        for name in ["definition", "api-anonymous", "apiAnonymous"] {
            let refused = content().check("ltm/rule", name, &"# é".into());
            assert_eq!(refused.unwrap_err().code, "bigip.content.ascii", "{name}");
        }
        assert!(
            refused
                .message
                .starts_with("line 2 of the iRule has 'ü' (U+00FC)")
        );
        assert!(
            content()
                .check("ltm/node", "description", &"Grüße".into())
                .is_ok()
        );
    }

    #[test]
    fn a_script_body_compares_after_the_change_of_the_device() {
        let sent = "when HTTP_REQUEST {\r\n    log local0. hit\r\n}\r\n\r\n";
        let stored = "    when HTTP_REQUEST {\n    log local0. hit\n}";
        assert_eq!(
            normalise(Normalise::Script, sent),
            normalise(Normalise::Script, stored)
        );
        assert_eq!(normalise(Normalise::None, "a \n"), "a \n");
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Settings of a WAF policy that the device keeps only while another setting
//! has one value. It answers 200 to a change of such a setting at any other
//! time, and drops it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, Kind, ObjectRef, Observation, Origin, Value};

use crate::{Change, Classification, Difference, FieldPath, Operation, Plan, Proposed, blocker};

const KIND: &str = "asm/policy";
const DAYS: [&str; 7] = [
    "auto-apply-on-mondays",
    "auto-apply-on-tuesdays",
    "auto-apply-on-wednesdays",
    "auto-apply-on-thursdays",
    "auto-apply-on-fridays",
    "auto-apply-on-saturdays",
    "auto-apply-on-sundays",
];
const TIMES: [&str; 2] = ["auto-apply-start-time", "auto-apply-end-time"];
const LEARNING: &str = "learning-mode";
const FREQUENCY: &str = "auto-apply-frequency";
const ALL_DAYS: &str = "auto-apply-on-all-days";
const ALL_TIMES: &str = "auto-apply-at-all-times";
const CORS: &str = "cors-enforcement-mode";
const REPLACE: &str = "replace-headers";
const LOGOUT: &str = "logout-urls";
const URL: &str = "asm/policy/url";
const SESSION: &str = "use-dynamic-session-id-in-url";

/// A setting that another one depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    /// The field.
    pub field: &'static str,
    /// The values that it can have.
    pub on: Vec<Value>,
    /// The field and the value that this one depends on in its turn. Without
    /// that value, the switch has no meaning.
    pub only: Option<(&'static str, &'static str)>,
}

impl Switch {
    fn new(field: &'static str, on: impl Into<Value>) -> Self {
        Self {
            field,
            on: vec![on.into()],
            only: None,
        }
    }

    fn among(field: &'static str, on: &[&str]) -> Self {
        Self {
            field,
            on: on.iter().map(|value| (*value).into()).collect(),
            only: None,
        }
    }

    /// The values that the field can have, as text.
    #[must_use]
    pub fn values(&self) -> String {
        let all: Vec<_> = self.on.iter().map(ToString::to_string).collect();
        all.join(" or ")
    }
}

/// The settings that a setting of a WAF policy or of a part depends on
/// (LAB-91, and lab reads of 21.1.0.4).
#[must_use]
pub fn switches(kind: &Kind, field: &str) -> Vec<Switch> {
    match kind.path().as_str() {
        KIND => of_policy(field),
        "asm/policy/url" => of_url(field),
        "asm/policy/websocket-url" => of_websocket_url(field),
        "asm/policy/response-page" => of_response_page(field),
        "asm/signature-sets" => match field {
            "signatures" => vec![Switch::new("type", "manual")],
            _ if field == "systems" || field.starts_with("filter-") => {
                vec![Switch::new("type", "filter-based")]
            }
            _ => vec![],
        },
        path => of_part(path, field),
    }
}

fn of_part(path: &str, field: &str) -> Vec<Switch> {
    match (path, field) {
        ("asm/policy/access-profile", "maximum-length") => {
            vec![Switch::new("enforce-maximum-length", true)]
        }
        ("asm/policy/access-profile", "key-files") => {
            vec![Switch::new("verify-digital-signature", true)]
        }
        ("asm/policy/flow", "check-post-data") => vec![Switch::new("allow-post-data", true)],
        ("asm/policy/flow", "check-query-string") => vec![Switch::new("allow-query-string", true)],
        ("asm/policy/csrf-url", "parameters-list") => {
            vec![Switch::new("required-parameters", "from-parameters-list")]
        }
        (
            "asm/policy/ip-exception",
            "ignore-anomalies"
            | "ignore-ip-reputation"
            | "never-log-requests"
            | "trusted-by-policy-builder",
        ) => vec![Switch::among(
            "block-requests",
            &["policy-default", "never"],
        )],
        ("asm/policy/microservice", "wildcard-includes-slash") => {
            vec![Switch::new("url-type", "wildcard")]
        }
        ("asm/policy/redirection-domain", "include-subdomains") => {
            vec![Switch::new("type", "explicit")]
        }
        ("asm/policy/section", "comment") => vec![Switch::among(
            "child-inheritance-status",
            &["accepted", "declined"],
        )],
        (
            "asm/policy/parameter" | "asm/policy/url-parameter" | "asm/policy/flow-parameter",
            "mandatory",
        ) => vec![Switch::new("type", "explicit")],
        ("asm/policy/url-parameter" | "asm/policy/flow-parameter", "check-metachars") => {
            vec![Switch::new("type", "wildcard")]
        }
        _ => vec![],
    }
}

fn of_response_page(field: &str) -> Vec<Switch> {
    const AJAX: [&str; 4] = [
        "ajax",
        "ajax-login",
        "failed-login-honeypot-ajax",
        "leaked-credentials-ajax",
    ];
    const OTHER: [&str; 10] = [
        "default",
        "captcha",
        "captcha-fail",
        "failed-login-honeypot",
        "graphql",
        "hijack",
        "leaked-credentials",
        "mobile",
        "persistent-flow",
        "xml",
    ];
    let ajax = Switch::among("type", &AJAX);
    let other = Switch::among("type", &OTHER);
    match field {
        "action" => vec![other],
        "header" | "content" => vec![other, Switch::new("action", "custom")],
        "redirect-url" => vec![other, Switch::new("action", "redirect")],
        "ajax-enabled" => vec![Switch::new("type", "ajax")],
        "ajax-action" => vec![ajax],
        "ajax-popup-message" => vec![ajax, Switch::new("ajax-action", "alert-popup")],
        "ajax-custom-content" => vec![ajax, Switch::new("ajax-action", "custom")],
        "ajax-redirect-url" => vec![ajax, Switch::new("ajax-action", "redirect")],
        _ => vec![],
    }
}

fn of_policy(field: &str) -> Vec<Switch> {
    // Only automatic learning has an automatic apply.
    let automatic = Switch::new(LEARNING, "automatic");
    let scheduled = Switch::new(FREQUENCY, "scheduled");
    let guard = Switch::new("data-guard-enabled", true);
    match field {
        FREQUENCY => vec![automatic],
        ALL_DAYS | ALL_TIMES => vec![automatic, scheduled],
        _ if DAYS.contains(&field) => vec![automatic, scheduled, Switch::new(ALL_DAYS, false)],
        _ if TIMES.contains(&field) => vec![automatic, scheduled, Switch::new(ALL_TIMES, false)],
        "dynamic-session-id-in-url" | "dynamic-session-id-description" => {
            vec![Switch::new(SESSION, true)]
        }
        "data-guard-custom-pattern-list"
        | "data-guard-first-custom-characters-to-expose"
        | "data-guard-last-custom-characters-to-expose" => {
            vec![guard, Switch::new("data-guard-custom-patterns", true)]
        }
        "data-guard-exception-pattern-list" => {
            vec![guard, Switch::new("data-guard-exception-patterns", true)]
        }
        "data-guard-file-content-formats" => {
            vec![
                guard,
                Switch::new("data-guard-file-content-detection", true),
            ]
        }
        // The device keeps these while data guard is off.
        "data-guard-enabled" | "data-guard-enforcement-mode" | "data-guard-enforcement-urls" => {
            vec![]
        }
        _ if field.starts_with("data-guard-") => vec![guard],
        "ip-intelligence-categories" => vec![Switch::new("ip-intelligence", true)],
        "deception-server-technology" => vec![Switch::new("deception-custom-responses", false)],
        "csrf-protection-enabled" => vec![],
        _ if field.starts_with("csrf-") => vec![Switch::new("csrf-protection-enabled", true)],
        _ => vec![],
    }
}

fn of_url(field: &str) -> Vec<Switch> {
    let wildcard = Switch::new("type", "wildcard");
    let flows = "flows-to-this-url-check";
    let frames = "rendering-in-frames";
    let protected = Switch::new("clickjacking-protection", true);
    let replace = Switch::new(CORS, REPLACE);
    match field {
        "wildcard-includes-slash" | "metachars-check" | "positional-parameters" => vec![wildcard],
        "metachar-overrides" => vec![wildcard, Switch::new("metachars-check", true)],
        _ if field == flows => vec![Switch::new("type", "explicit")],
        "is-entry-point" | "is-referrer" => vec![Switch::new(flows, true)],
        "can-change-domain-cookie" => {
            vec![Switch::new(flows, true), Switch::new("is-referrer", true)]
        }
        _ if field == frames => vec![protected],
        "rendering-in-frames-only-from" => vec![protected, Switch::new(frames, "only-from")],
        "method-overrides" => vec![Switch::new("override-methods", true)],
        "cors-allowed-origins" => vec![
            Switch {
                on: vec!["enforce".into(), REPLACE.into()],
                ..replace
            },
            Switch {
                only: Some((CORS, REPLACE)),
                ..Switch::new("cors-allow-origins-mode", "replace-with")
            },
        ],
        "cors-allowed-methods" => vec![replace, Switch::new("cors-check-allowed-methods", true)],
        "cors-allowed-headers" => vec![replace, Switch::new("cors-check-allowed-headers", true)],
        "cors-exposed-headers" => vec![replace, Switch::new("cors-check-exposed-headers", true)],
        "cors-allow-credentials" => vec![replace, Switch::new("cors-check-credentials", true)],
        "cors-maximum-age" => vec![replace, Switch::new("cors-check-maximum-age", true)],
        _ if field.starts_with("cors-") && field != CORS => vec![replace],
        _ => vec![],
    }
}

fn of_websocket_url(field: &str) -> Vec<Switch> {
    let wildcard = Switch::new("type", "wildcard");
    let binary = Switch::new("allow-binary-message", true);
    match field {
        "allow-binary-message" | "allow-json-message" | "allow-text-message" => {
            vec![Switch::new("is-allowed", true)]
        }
        "wildcard-includes-slash" | "metachars-check" => vec![wildcard],
        "metachar-overrides" => vec![wildcard, Switch::new("metachars-check", true)],
        "cors-allowed-origins" => vec![Switch::new(CORS, "enforce")],
        "check-binary-message-max-size" => vec![binary],
        "binary-message-max-size" => {
            vec![binary, Switch::new("check-binary-message-max-size", true)]
        }
        "message-frame-max-size" => vec![Switch::new("check-message-frame-max-size", true)],
        "message-frame-max-count" => vec![Switch::new("check-message-frame-max-count", true)],
        "json-profile" => vec![Switch::new("allow-json-message", true)],
        "plain-text-profile" => vec![Switch::new("allow-text-message", true)],
        _ => vec![],
    }
}

/// The first switch that keeps a setting without a value, for the values that
/// `now` gives. It gets a switch, and tells whether a switch without a known
/// value is off.
pub fn off(
    kind: &Kind,
    field: &str,
    now: impl Fn(&str) -> Option<Value>,
    unknown: bool,
) -> Option<Switch> {
    switches(kind, field).into_iter().find(|switch| {
        let applies = |(field, value): (&str, &str)| now(field) == Some(value.into());
        switch.only.is_none_or(applies)
            && now(switch.field).map_or(unknown, |value| !switch.on.contains(&value))
    })
}

/// Whether a program can set a field that has no value now, but the service then
/// has no form that clears it again. A switch that is off clears it.
pub(crate) fn stays(object: &Observation, field: &str) -> bool {
    let kind = &object.key.kind;
    let is_reference = matches!(
        (kind.path().as_str(), field),
        (KIND, "deception-server-technology")
            | (URL, "access-profile")
            | (
                "asm/policy/websocket-url",
                "json-profile" | "plain-text-profile"
            )
    );
    let now = |name: &str| object.field(name).value().cloned();
    is_reference && off(kind, field, now, true).is_none()
}

/// True when both texts have the same lines.
pub(crate) fn same_lines(one: &str, other: &str) -> bool {
    let lines = |text: &str| -> BTreeSet<String> { text.lines().map(str::to_owned).collect() };
    lines(one) == lines(other)
}

/// Whether the field is a set with one item on each line. The service sorts its
/// items.
pub(crate) fn is_set(kind: &Kind, field: &str) -> bool {
    match kind.path().as_str() {
        KIND => matches!(
            field,
            "allowed-response-codes"
                | "custom-xff-headers"
                | "data-guard-file-content-formats"
                | "deception-status-codes"
                | "ip-intelligence-categories"
                | "login-enforcement-authenticated-urls"
                | LOGOUT
        ),
        "asm/signature-sets" | "asm/signatures" => matches!(field, "signatures" | "systems"),
        "asm/policy/access-profile" => field == "key-files",
        "asm/policy/login-page" => field == "response-http-status-omits",
        "asm/policy/microservice" => field.ends_with("-overrides"),
        "asm/policy/url" | "asm/policy/websocket-url" => matches!(
            field,
            "cors-allowed-headers"
                | "cors-allowed-methods"
                | "cors-allowed-origins"
                | "cors-exposed-headers"
                | "dynamic-flows"
                | "metachar-overrides"
                | "method-overrides"
                | "positional-parameters"
        ),
        _ => false,
    }
}

/// A value in a line of a table. A space, a `%`, a quote and a control character
/// are in the form of a URL, such as `%20`. A value that is not there is `-`.
#[must_use]
pub fn cell(text: &str) -> String {
    match text {
        "" => return "-".into(),
        "-" => return "%2D".into(),
        _ => {}
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() || matches!(c, '%' | '"') {
            let mut bytes = [0; 4];
            for byte in c.encode_utf8(&mut bytes).bytes() {
                let _ = write!(out, "%{byte:02X}");
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether the service deletes the part with this URL. The names of the flows and
/// of the parameters start with the URLs.
fn is_of_url(part: &ObjectRef, url: &str) -> bool {
    let name = part.name.as_deref().unwrap_or_default();
    let mut words = name.split(' ');
    let url = cell(url);
    match part.kind.path().as_str() {
        "asm/policy/login-page" | "asm/policy/brute-force" => cell(name) == url,
        "asm/policy/url-parameter" => words.next() == Some(&url),
        "asm/policy/flow" | "asm/policy/flow-parameter" => words.take(2).any(|word| word == url),
        _ => false,
    }
}

/// Adds what the service deletes with a URL, so that the preview shows it.
pub(crate) fn delete_with_url(baselines: &BTreeMap<ObjectRef, Observation>, plan: &mut Plan) {
    let is_delete =
        |op: &&Operation| op.target.kind.path() == URL && matches!(op.change, Change::Delete);
    let deleted = plan.operations.iter().filter(is_delete);
    let urls: Vec<ObjectRef> = deleted.map(|op| op.target.clone()).collect();
    for url in &urls {
        let Some(owner) = url.parent.as_deref().and_then(|key| baselines.get(key)) else {
            continue;
        };
        let name = url.name.as_deref().unwrap_or_default();
        let mut lost = Vec::new();
        let parts = owner.parts.values().map(|part| &part.key);
        for part in parts.filter(|part| is_of_url(part, name)) {
            let mut changes = plan.operations.iter().filter(|op| op.target == *part);
            match changes.next().map(|op| &op.change) {
                Some(Change::Delete) => {}
                Some(_) => plan.blockers.push(blocker(
                    Class::Invalid,
                    "bigip.preview.path",
                    format!("{part} cannot stay: BIG-IP deletes it with {url}"),
                    part,
                )),
                None => lost.push(part.clone()),
            }
        }
        for key in &lost {
            plan.irreversible.push(deleted_with(url, &key.to_string()));
            plan.differences.push(Difference {
                key: key.clone(),
                path: FieldPath(vec![]),
                before: FieldState::Unset,
                proposed: Proposed::Absent,
                classification: Classification::ManagedChange,
                baseline: owner.provenance.revision,
            });
            plan.operations.push(Operation {
                target: key.clone(),
                field: None,
                change: Change::Delete,
                inverse: Change::Irreversible,
            });
        }
    }
    let owners: BTreeSet<&ObjectRef> = urls
        .iter()
        .filter_map(|url| url.parent.as_deref())
        .collect();
    for owner in owners.into_iter().filter_map(|key| baselines.get(key)) {
        delete_logout(owner, &urls, plan);
    }
}

/// Takes the lines of the deleted URLs out of the logout pages.
fn delete_logout(owner: &Observation, urls: &[ObjectRef], plan: &mut Plan) {
    let field = owner.field(LOGOUT);
    let Some(before @ Value::Text(text)) = field.value() else {
        return;
    };
    let is_logout = |op: &Operation| op.target == owner.key && op.field.as_deref() == Some(LOGOUT);
    if plan.operations.iter().any(is_logout) {
        return;
    }
    let of_line = |line: &str| {
        let word = line.split(' ').next().unwrap_or_default();
        urls.iter().find(|url| {
            url.parent.as_deref() == Some(&owner.key)
                && cell(url.name.as_deref().unwrap_or_default()) == word
        })
    };
    let Some(url) = text.lines().find_map(of_line) else {
        return;
    };
    let kept: Vec<_> = text
        .lines()
        .filter(|line| of_line(line).is_none())
        .collect();
    let after = Value::Text(kept.join("\n").into());
    plan.irreversible
        .push(deleted_with(url, &format!("its line of {LOGOUT}")));
    plan.differences.push(Difference {
        key: owner.key.clone(),
        path: FieldPath::new([LOGOUT]),
        before: FieldState::explicit(before.clone()),
        proposed: Proposed::Value(after.clone()),
        classification: Classification::ManagedChange,
        baseline: owner.provenance.revision,
    });
    plan.operations.push(Operation {
        target: owner.key.clone(),
        field: Some(LOGOUT.into()),
        change: Change::Set(after),
        inverse: Change::Irreversible,
    });
}

/// A create names the URL by an identifier that it gets only after the task that
/// makes it, so one task cannot give both back.
fn deleted_with(url: &ObjectRef, what: &str) -> Problem {
    blocker(
        Class::Unsupported,
        "bigip.preview.irreversible",
        format!(
            "the delete of {url} cannot be undone: BIG-IP also deletes {what}, and one request cannot make both again"
        ),
        url,
    )
}

/// The policy or the part, as the baseline has it.
fn observed<'b>(
    baselines: &'b BTreeMap<ObjectRef, Observation>,
    key: &ObjectRef,
) -> Option<&'b Observation> {
    baselines.get(key).or_else(|| {
        let owner = baselines.get(key.parent.as_deref()?)?;
        owner.parts.values().find(|part| part.key == *key)
    })
}

/// Adds the clear of each setting that a change of its switch removes, so that
/// the preview shows the loss and a revert gives the value back.
pub(crate) fn clear_details(baselines: &BTreeMap<ObjectRef, Observation>, plan: &mut Plan) {
    let mut lost = Vec::new();
    let targets: BTreeSet<_> = plan
        .operations
        .iter()
        .filter(|op| op.field.is_some())
        .map(|op| op.target.clone())
        .collect();
    for target in targets {
        let Some(object) = observed(baselines, &target) else {
            continue;
        };
        let change = |name: &str| {
            let mut all = plan.operations.iter();
            all.find(|op| op.target == target && op.field.as_deref() == Some(name))
                .map(|op| &op.change)
        };
        let now = |name: &str| match change(name) {
            Some(Change::Set(value)) => Some(value.clone()),
            Some(_) => None,
            None => object.field(name).value().cloned(),
        };
        for (name, state) in &object.fields {
            let FieldState::Known {
                value,
                origin: Origin::Explicit,
            } = state
            else {
                continue;
            };
            let all = switches(&target.kind, name);
            let changed = all.iter().any(|switch| change(switch.field).is_some());
            if changed && off(&target.kind, name, now, true).is_some() {
                lost.push((target.clone(), name.clone(), value.clone()));
            }
        }
    }
    for (target, name, value) in lost {
        let changes = |op: &Operation| op.target == target && op.field.as_ref() == Some(&name);
        if plan.operations.iter().any(changes) {
            continue;
        }
        // An edit can name a part by its own key, or by a path of the policy.
        let part = target.name.as_ref();
        let named = |d: &Difference| {
            d.path.0.last() == Some(&name)
                && (d.key == target
                    || target.parent.as_deref() == Some(&d.key)
                        && part.is_some_and(|part| d.path.0.contains(part)))
        };
        if plan.differences.iter().any(named) {
            plan.blockers.push(blocker(
                Class::Invalid,
                "bigip.preview.path",
                format!("{target} {name} cannot stay: BIG-IP removes it with this change"),
                &target,
            ));
            continue;
        }
        let revision = observed(baselines, &target).and_then(|it| it.provenance.revision);
        plan.differences.push(Difference {
            key: target.clone(),
            path: FieldPath::new([name.as_ref()]),
            before: FieldState::explicit(value.clone()),
            proposed: Proposed::Default,
            classification: Classification::ManagedChange,
            baseline: revision,
        });
        plan.operations.push(Operation {
            target,
            field: Some(name),
            change: Change::Clear,
            inverse: Change::Set(value),
        });
    }
}

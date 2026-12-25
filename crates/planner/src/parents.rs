// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The values that a profile or a monitor takes from its parent when a create
//! leaves a field out (WB-092).

use std::collections::BTreeMap;

use bigip_call::secret::is_secret;
use bigip_object::{FieldState, Form, Kind, ObjectRef, Observation, Origin, Schema, Value};

use crate::parts;

const PARENT: &str = "defaults-from";
/// A child without a description has none, also when its parent has one. The lab
/// saw that for each kind that it tried.
const OWN: &str = "description";

/// The fields that take `none` in a create, and then do not have the value of the
/// parent. A lab run on 21.1.0.4 shows each one, over REST and tmsh. `cert`, `key`
/// and `cipherlist` of an HTTPS monitor are not here: tmsh warns that they are
/// deprecated.
#[must_use]
pub fn takes_none(kind: &Kind, field: &str) -> bool {
    none_fields(kind).contains(&field)
}

fn none_fields(kind: &Kind) -> &'static [&'static str] {
    match kind.path().as_str() {
        "ltm/profile/http" => &[
            "basic-auth-realm",
            "encrypt-cookies",
            "fallback-host",
            "fallback-status-codes",
            "header-erase",
            "header-insert",
            "lws-separator",
            "response-headers-permitted",
            "via-host-name",
            "xff-alternative-names",
        ],
        "ltm/profile/server-ssl" => &["cert", "chain", "key"],
        "ltm/profile/tcp" => &["tcp-options"],
        "ltm/monitor/http" | "ltm/monitor/https" => &["recv", "recv-disable", "send", "username"],
        "ltm/monitor/tcp" | "ltm/monitor/udp" => &["recv", "recv-disable", "send"],
        "ltm/monitor/dns" => &["recv"],
        "ltm/monitor/ldap" => &["base", "filter", "mandatory-attributes", "username"],
        "ltm/monitor/radius" => &["nas-ip-address", "username"],
        "ltm/monitor/sip" => &["filter", "filter-neg", "headers", "request"],
        "ltm/monitor/mysql" => &[
            "database",
            "recv",
            "recv-column",
            "recv-row",
            "send",
            "username",
        ],
        "ltm/monitor/external" => &["args", "run"],
        "ltm/monitor/ftp" => &["filename", "username"],
        "ltm/monitor/smtp" => &["domain"],
        _ => &[],
    }
}

/// Puts `none` in a create for each field that has no value, so that the object
/// does not get the value of its parent.
pub(crate) fn keep_none(object: &Observation, created: &mut BTreeMap<Box<str>, Value>) {
    if !has_parent(object) {
        return;
    }
    for name in none_fields(&object.key.kind) {
        let state = object.fields.get(*name).unwrap_or(&FieldState::Unset);
        if is_left_out(state) && text(state).is_none() && !created.contains_key(*name) {
            created.insert((*name).into(), "none".into());
        }
    }
}

/// The parent of a profile or a monitor, if a read gave its full name.
#[must_use]
pub fn parent(object: &Observation) -> Option<ObjectRef> {
    let name = text(&object.field(PARENT))?;
    name.starts_with('/')
        .then(|| ObjectRef::new(object.key.kind.as_str(), &name))
}

/// Whether the object has a parent, also one whose full name is not known.
#[must_use]
pub fn has_parent(object: &Observation) -> bool {
    text(&object.field(PARENT)).is_some()
}

/// Whether the object follows its parent after its create. The lab saw it for each
/// profile and persistence profile that it tried, and for no monitor.
#[must_use]
pub fn follows(object: &Observation) -> bool {
    let path = object.key.kind.path();
    let is_follower = ["ltm/profile/", "ltm/persistence/"]
        .iter()
        .any(|start| path.starts_with(start));
    is_follower && has_parent(object)
}

/// Each of these fields of a profile that can follow its parent now, because both
/// have the same value. BIG-IP does not show which value is the own one of the
/// profile, and it makes a value that a write gives an own one. A monitor takes
/// the values of its parent only at its create.
#[must_use]
pub fn followed<'f>(
    child: &Observation,
    parent: Option<&Observation>,
    fields: impl IntoIterator<Item = &'f str>,
) -> Vec<&'f str> {
    if !follows(child) {
        return vec![];
    }
    let same = |name: &str| {
        parent.is_none_or(|parent| text(&value(child, name)) == text(&value(parent, name)))
    };
    let fields = fields.into_iter();
    fields
        .filter(|name| !matches!(*name, PARENT | OWN) && same(name))
        .collect()
}

/// The value of a field, or of a member of a nested block such as `hsts.mode`.
fn value(object: &Observation, name: &str) -> FieldState {
    let member = name.split_once('.').and_then(|(block, member)| {
        let [one] = &object.blocks.get(block)?[..] else {
            return None;
        };
        Some(one.field(member))
    });
    member.unwrap_or_else(|| object.field(name))
}

/// The value of a field as text. `none`, an empty list and a field that is not
/// set are no value.
fn text(state: &FieldState) -> Option<String> {
    let text = match state {
        FieldState::Known {
            value: Value::List(items),
            ..
        } if items.is_empty() => return None,
        FieldState::Known { value, .. } => value.to_string(),
        FieldState::Opaque(text) => text.split_whitespace().collect::<Vec<_>>().join(" "),
        _ => return None,
    };
    let is_empty =
        matches!(&*text, "" | "none" | "[]") || text.starts_with('{') && text[1..].trim() == "}";
    (!is_empty).then_some(text)
}

/// Whether a create leaves the field out because it has no own value.
fn is_left_out(state: &FieldState) -> bool {
    match state {
        FieldState::Unread(_) => false,
        FieldState::Known {
            origin: Origin::Explicit,
            ..
        }
        | FieldState::Opaque(_) => text(state).is_none(),
        _ => true,
    }
}

/// Whether a create of this object leaves out a field that a parent can have.
#[must_use]
pub fn can_inherit(child: &Observation, created: &BTreeMap<Box<str>, Value>) -> bool {
    has_parent(child)
        && child.fields.iter().any(|(name, state)| {
            &**name != OWN && !created.contains_key(name) && is_left_out(state)
        })
}

/// Each field that has another value after a create with these fields, and the
/// value of the parent there. A secret field has no value here.
#[must_use]
pub fn inherited(
    child: &Observation,
    parent: &Observation,
    created: &BTreeMap<Box<str>, Value>,
    schema: Option<&Schema>,
) -> Vec<(Box<str>, Option<String>)> {
    let kind = &child.key.kind;
    let known = schema.and_then(|schema| schema.get(kind));
    let is_own = |name: &str, state: &FieldState| {
        !matches!(name, PARENT | OWN)
            && !name.ends_with("Reference")
            && !created.contains_key(name)
            && !parts::is_reported(kind, name, state)
            && known
                .and_then(|known| known.get(name))
                .is_none_or(|field| !field.device && !matches!(field.form, Form::Parts(_)))
    };
    let fields = parent.fields.iter().filter_map(|(name, state)| {
        let value = text(state)?;
        // A source can leave out a field without a value.
        let own = child.fields.get(name).unwrap_or(&FieldState::Unset);
        (is_own(name, state) && is_left_out(own) && text(own).as_ref() != Some(&value)).then(|| {
            (
                name.clone(),
                (!is_secret(&kind.path(), name)).then_some(value),
            )
        })
    });
    fields.collect()
}

#[cfg(test)]
mod tests {
    use bigip_object::Provenance;

    use super::*;

    fn profile(name: &str, fields: &[(&str, FieldState)]) -> Observation {
        let provenance = Provenance {
            source: "fixture".into(),
            revision: Some(1),
            complete: true,
        };
        let key = ObjectRef::new("ltm/profile/http", name);
        let mut object = Observation::present("east", key, provenance);
        for (name, state) in fields {
            object.fields.insert((*name).into(), state.clone());
        }
        object
    }

    #[test]
    fn only_a_field_without_an_own_value_takes_that_of_the_parent() {
        let set = |text: &str| FieldState::explicit(text);
        let default = |text: &str| FieldState::default_value(Value::from(text), "ltm-1");
        let child = profile(
            "/P/web",
            &[
                (PARENT, set("/P/base")),
                ("description", FieldState::Unset),
                ("fallback-host", FieldState::Unset),
                ("header-erase", FieldState::Opaque("none".into())),
                ("server-agent-name", set("own")),
                ("lws-width", default("80")),
                ("via-request", default("preserve")),
            ],
        );
        let parent = profile(
            "/P/base",
            &[
                (PARENT, set("/Common/http")),
                ("description", set("words")),
                ("fallback-host", set("http://a.example")),
                ("header-erase", FieldState::Opaque("X-Old".into())),
                ("header-insert", FieldState::Opaque("none".into())),
                ("xff-alternative-names", FieldState::Opaque("{ }".into())),
                (
                    "encrypt-cookie-secret",
                    FieldState::Opaque("<encrypted> 1".into()),
                ),
                ("server-agent-name", set("BigIP")),
                ("lws-width", default("100")),
                ("via-request", default("preserve")),
            ],
        );
        assert_eq!(super::parent(&child).unwrap(), parent.key);
        let names = [
            "description",
            "lws-width",
            "server-agent-name",
            "via-request",
        ];
        assert_eq!(followed(&child, Some(&parent), names), ["via-request"]);
        assert_eq!(followed(&child, None, names), names[1..]);
        assert_eq!(followed(&profile("/P/x", &[]), None, names), [""; 0]);
        let mut other = child.clone();
        other.key = ObjectRef::new("ltm/persistence/cookie", "/P/web");
        assert!(follows(&other));
        other.key = ObjectRef::new("ltm/monitor/http", "/P/web");
        assert!(!follows(&other));
        let created = BTreeMap::from([("server-agent-name".into(), "own".into())]);
        assert!(can_inherit(&child, &created));
        let found = inherited(&child, &parent, &created, None);
        let found: Vec<_> = found.iter().map(|(n, v)| (&**n, v.as_deref())).collect();
        assert_eq!(
            found,
            [
                ("encrypt-cookie-secret", None),
                ("fallback-host", Some("http://a.example")),
                ("header-erase", Some("X-Old")),
                ("lws-width", Some("100")),
            ]
        );
        let with_none = BTreeMap::from([("fallback-host".into(), "none".into())]);
        let left = inherited(&child, &parent, &with_none, None);
        assert!(left.iter().all(|(name, _)| &**name != "fallback-host"));
    }

    #[test]
    fn a_create_has_none_for_each_empty_field_that_takes_it() {
        let set = |text: &str| FieldState::explicit(text);
        let mut child = profile(
            "/P/up",
            &[("send", set("GET /")), ("recv", FieldState::Unset)],
        );
        child.key = ObjectRef::new("ltm/monitor/http", "/P/up");
        let mut alone = BTreeMap::new();
        keep_none(&child, &mut alone);
        assert!(alone.is_empty(), "it has no parent");

        child.fields.insert(PARENT.into(), set("/Common/http"));
        let mut created = BTreeMap::from([("send".into(), "GET /".into())]);
        keep_none(&child, &mut created);
        let fields: Vec<_> = created.iter().map(|(n, v)| (&**n, v.to_string())).collect();
        let none = || "none".to_owned();
        assert_eq!(
            fields,
            [
                ("recv", none()),
                ("recv-disable", none()),
                ("send", "GET /".to_owned()),
                ("username", none()),
            ]
        );
    }
}

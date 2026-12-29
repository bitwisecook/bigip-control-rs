// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Options of a profile and of a virtual server that the catalogue does not
//! describe as they are, in the forms that a create takes. Lab runs on 21.1.0.4 show each one.

use bigip_object::{Kind, Value};
use bigip_planner::Change;
use serde_json::Value as Json;

fn is_ssl(kind: &Kind) -> bool {
    matches!(
        kind.path().as_str(),
        "ltm/profile/client-ssl" | "ltm/profile/server-ssl"
    )
}

/// Whether `none` is a value of its own. An SSL profile without options is not a
/// profile with the options of its parent, and `none` is one of the words of some
/// database variables.
pub(crate) fn keeps_none(kind: &Kind, name: &str, text: &str) -> bool {
    text == "none"
        && (name == "options" && is_ssl(kind) || bigip_planner::variables::is_variable(kind))
}

fn is_http(kind: &Kind) -> bool {
    kind.path() == "ltm/profile/http"
}

/// The property of REST, which takes the block as a read gives it, also without
/// the addresses of other objects.
pub(crate) fn rest_value(kind: &Kind, name: &str, change: &Change) -> Option<Json> {
    let Change::Set(Value::Text(text)) = change else {
        return None;
    };
    let mut value: Json = serde_json::from_str(text).ok()?;
    let known = match name {
        "enforcement" | "explicitProxy" | "hsts" | "sflow" => is_http(kind) && value.is_object(),
        "persist" => kind.path() == "ltm/virtual" && value.is_array(),
        _ => false,
    };
    let items = match &mut value {
        Json::Array(items) => items.as_mut_slice(),
        value => std::slice::from_mut(value),
    };
    for item in items.iter_mut().filter_map(Json::as_object_mut) {
        item.retain(|name, _| !name.ends_with("Reference"));
    }
    known.then_some(value)
}

/// Whether the value goes to REST as a JSON value, and no text in it has a double
/// quote, which BIG-IP does not keep.
pub(crate) fn is_json(kind: &Kind, name: &str, value: &Value) -> bool {
    fn is_plain(value: &Json) -> bool {
        match value {
            Json::String(text) => !text.contains(['"', '\n', '\r']),
            Json::Array(items) => items.iter().all(is_plain),
            Json::Object(fields) => fields.values().all(is_plain),
            _ => true,
        }
    }
    let change = Change::Set(value.clone());
    rest_value(kind, name, &change).is_some_and(|value| is_plain(&value))
}

/// The setting of tmsh. A list of names needs a verb that its listing does not
/// have.
pub(crate) fn tmsh_setting(kind: &Kind, name: &str, change: &Change) -> Option<String> {
    let Change::Set(value) = change else {
        return None;
    };
    let words = |names: &[Value]| {
        let names: Vec<_> = names.iter().map(ToString::to_string).collect();
        names.join(" ")
    };
    match (name, value) {
        ("options" | "c3d-cert-extension-includes", Value::List(names))
            if is_ssl(kind) && !names.is_empty() =>
        {
            Some(format!("{name} {{ {} }}", words(names)))
        }
        ("persist", Value::Text(text)) if kind.path() == "ltm/virtual" && text.starts_with('{') => {
            Some(format!("{name} replace-all-with {text}"))
        }
        ("allow" | "exclude" | "require", Value::List(names))
            if kind.path() == "ltm/cipher/group" && !names.is_empty() =>
        {
            Some(format!("{name} replace-all-with {{ {} }}", words(names)))
        }
        _ if !is_http(kind) => None,
        ("fallback-status-codes" | "response-headers-permitted", Value::List(names))
            if !names.is_empty() =>
        {
            Some(format!("{name} add {{ {} }}", words(names)))
        }
        ("explicit-proxy" | "hsts" | "sflow", Value::Text(text)) if text.starts_with('{') => {
            let block = text.replace("host-names {", "host-names replace-all-with {");
            Some(format!("{name} {block}"))
        }
        ("encrypt-cookies", Value::List(names)) if !names.is_empty() => {
            Some(format!("{name} replace-all-with {{ {} }}", words(names)))
        }
        ("enforcement", Value::Text(text)) if text.starts_with('{') => {
            let block = text.replace("known-methods {", "known-methods replace-all-with {");
            Some(format!("{name} {block}"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{rest::rest_field, tmsh};
    use bigip_object::ObjectRef;

    #[test]
    fn a_block_goes_back_in_the_form_that_a_create_takes() {
        let key = ObjectRef::new("ltm/profile/http", "/P/web");
        let cookies = |names: &[&str]| {
            Change::Set(Value::List(names.iter().map(|n| Value::from(*n)).collect()))
        };
        let listed = Change::Set("{ known-methods { GET PUT } max-requests 0 }".into());
        for (name, change, sent) in [
            (
                "encrypt-cookies",
                cookies(&["one", "two"]),
                "encrypt-cookies replace-all-with { one two }",
            ),
            ("encrypt-cookies", cookies(&[]), "encrypt-cookies none"),
            (
                "enforcement",
                listed,
                "enforcement { known-methods replace-all-with { GET PUT } max-requests 0 }",
            ),
        ] {
            let setting = tmsh::tmsh_setting(&key.kind, &key, name, &change, true);
            assert_eq!(setting.unwrap(), sent);
        }
        let text = "ltm profile http /P/web {\n    encrypt-cookies { one two }\n    enforcement {\n        \
                    known-methods { GET PUT }\n        max-requests 0\n    }\n    partition P\n}\n";
        let read = crate::ReadPlan {
            names: vec![key.clone()],
            ..crate::ReadPlan::default()
        };
        let batch = tmsh::read_text(text, "/", &read, "tmsh");
        let view = crate::assemble("east", batch, &crate::Read::key(key.clone())).unwrap();
        let seen = [(key.clone(), view.observation(&key).unwrap().clone())];
        let delete = [bigip_planner::Edit::Delete { key: key.clone() }];
        let plan = bigip_planner::plan_with(&seen.into(), &delete, Some(crate::schema()));
        assert_eq!(plan.irreversible, []);
        let Change::Create(back) = &plan.operations[0].inverse else {
            panic!("{plan:?}")
        };
        let setting = |name: &str| {
            let change = Change::Set(back[name].clone());
            tmsh::tmsh_setting(&key.kind, &key, name, &change, true).unwrap()
        };
        assert_eq!(
            setting("encrypt-cookies"),
            "encrypt-cookies replace-all-with { one two }"
        );
        assert_eq!(
            setting("enforcement"),
            "enforcement { known-methods replace-all-with { GET PUT } max-requests 0 }"
        );

        let block = r#"{"knownMethods":["GET"],"maxRequests":0}"#;
        for (name, change, sent) in [
            ("enforcement", Change::Set(block.into()), block),
            ("encryptCookies", cookies(&[]), "[]"),
            ("encryptCookies", cookies(&["one"]), r#"["one"]"#),
        ] {
            let (property, value) = rest_field(&key.kind, &key, name, &change).unwrap();
            assert_eq!((&*property, &*value.to_string()), (name, sent));
        }
    }

    /// The settings of the create that gives a deleted object back, or why
    /// there is none.
    fn way_back(kind: &str, name: &str, body: &str) -> Result<Vec<String>, String> {
        let key = ObjectRef::new(kind, name);
        let words = kind.replace('/', " ");
        let text = format!("{words} {} {{\n{body}\n}}\n", &name[1..]);
        let read = crate::ReadPlan {
            names: vec![key.clone()],
            ..crate::ReadPlan::default()
        };
        let batch = tmsh::read_text(&text, "/", &read, "tmsh");
        let view = crate::assemble("east", batch, &crate::Read::key(key.clone())).unwrap();
        let seen = [(key.clone(), view.observation(&key).unwrap().clone())];
        let delete = [bigip_planner::Edit::Delete { key: key.clone() }];
        let plan = bigip_planner::plan_with(&seen.into(), &delete, Some(crate::schema()));
        if let Some(why) = plan.irreversible.first() {
            return Err(why.message.clone());
        }
        let Change::Create(back) = &plan.operations[0].inverse else {
            panic!("{plan:?}")
        };
        let settings = back.iter().map(|(name, value)| {
            let change = Change::Set(value.clone());
            tmsh::tmsh_setting(&key.kind, &key, name, &change, true).unwrap()
        });
        Ok(settings.collect())
    }

    /// The forms of the lab run on `5dd604ce`.
    #[test]
    fn profiles_and_persistence_go_back_in_the_forms_that_the_lab_sent() {
        let proxy = "explicit-proxy {\n    default-connect-handling deny\n    dns-resolver none\n    \
                     host-names none\n}";
        for (kind, body, sent) in [
            (
                "ltm/profile/client-ssl",
                "options { dont-insert-empty-fragments no-tlsv1.3 }",
                "options { dont-insert-empty-fragments no-tlsv1.3 }",
            ),
            (
                "ltm/profile/server-ssl",
                "c3d-cert-extension-includes { basic-constraints key-usage }",
                "c3d-cert-extension-includes { basic-constraints key-usage }",
            ),
            (
                "ltm/profile/http",
                proxy,
                "explicit-proxy { default-connect-handling deny dns-resolver none host-names none }",
            ),
            (
                "ltm/profile/http",
                "explicit-proxy {\n    dns-resolver P/res\n    host-names { a.example b.example }\n    route-domain 0\n    tunnel-name http-tunnel\n}",
                "explicit-proxy { dns-resolver /P/res host-names replace-all-with { a.example b.example } route-domain 0 tunnel-name /Common/http-tunnel }",
            ),
            (
                "ltm/profile/http",
                "oneconnect-status-reuse \"200 206\"",
                "oneconnect-status-reuse \"200 206\"",
            ),
            (
                "ltm/profile/http",
                "hsts {\n    include-subdomains enabled\n    mode disabled\n}",
                "hsts { include-subdomains enabled mode disabled }",
            ),
            (
                "ltm/profile/http",
                "sflow {\n    poll-interval 0\n    poll-interval-global yes\n}",
                "sflow { poll-interval 0 poll-interval-global yes }",
            ),
            (
                "ltm/profile/http",
                "fallback-status-codes { 404 500-503 }",
                "fallback-status-codes add { 404 500-503 }",
            ),
            (
                "ltm/profile/http",
                "response-headers-permitted { Server Date }",
                "response-headers-permitted add { Server Date }",
            ),
            (
                "ltm/virtual",
                "persist {\n    cookie {\n        default yes\n    }\n    P/own {\n        default no\n    }\n}",
                "persist replace-all-with { /Common/cookie { default yes } /P/own { default no } }",
            ),
        ] {
            let back = way_back(kind, "/P/web", body).unwrap();
            assert!(back.iter().any(|one| one == sent), "{kind}: {back:?}");
        }
        for (kind, body) in [
            (
                "ltm/profile/http",
                "explicit-proxy {\n    bad-request-message \"a  b\"\n}",
            ),
            (
                "ltm/profile/client-ssl",
                "hello-extension-includes { one two }",
            ),
        ] {
            let why = way_back(kind, "/P/web", body).unwrap_err();
            assert!(why.contains("a create cannot give back"), "{why}");
        }
    }

    /// What `list all-properties` gives for a new HTTP profile on 21.1.0.4.
    #[test]
    fn a_whole_http_profile_goes_back_over_tmsh() {
        let body = include_str!("http-profile.txt");
        let back = way_back("ltm/profile/http", "/P/web", body).unwrap();
        for sent in [
            "defaults-from /Common/http",
            "oneconnect-status-reuse \"200 206\"",
            "fallback-host none",
            "encrypt-cookies none",
            "hsts { include-subdomains enabled maximum-age 16070400 mode disabled preload disabled }",
        ] {
            assert!(back.iter().any(|one| one == sent), "{sent}: {back:#?}");
        }
    }

    /// tmsh lists a name without its first slash.
    #[test]
    fn a_name_goes_back_with_its_folder_or_not_at_all() {
        for (kind, field, name) in [
            (
                "ltm/profile/server-ssl",
                "log-publisher",
                "Common/sys-ssl-publisher",
            ),
            ("ltm/profile/server-ssl", "ca-file", "Common/ca-bundle.crt"),
            ("net/self", "traffic-group", "Common/traffic-group-1"),
            ("net/self", "vlan", "Common/one"),
            (
                "ltm/virtual-address",
                "traffic-group",
                "Common/traffic-group-1",
            ),
            ("net/tunnels/tunnel", "profile", "Common/gre"),
            ("apm/profile/access", "customization-group", "P/web"),
        ] {
            let back = way_back(kind, "/P/web", &format!("{field} {name}")).unwrap();
            let sent = format!("{field} /{name}");
            assert!(back.contains(&sent), "{kind}: {back:?}");
        }
        for name in ["Common/one", "P/one"] {
            let body = format!("new-option {name}");
            let why = way_back("ltm/profile/server-ssl", "/P/web", &body).unwrap_err();
            assert!(why.contains("without its first slash"), "{why}");
        }
        let other = way_back("ltm/profile/server-ssl", "/P/web", "new-option text/html");
        assert!(other.unwrap().contains(&"new-option text/html".to_owned()));
    }
}

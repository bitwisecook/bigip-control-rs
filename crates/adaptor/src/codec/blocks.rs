// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Options of an HTTP profile that the catalogue does not describe, in the
//! forms that a create takes. Lab runs on 21.1.0.4 show each one.

use bigip_object::{Kind, Value};
use bigip_planner::Change;
use serde_json::Value as Json;

fn is_http(kind: &Kind) -> bool {
    kind.path() == "ltm/profile/http"
}

/// The property of REST, which takes the block as a read gives it.
pub(crate) fn rest_value(kind: &Kind, name: &str, change: &Change) -> Option<Json> {
    match change {
        Change::Set(Value::Text(text)) if is_http(kind) && name == "enforcement" => {
            let value: Json = serde_json::from_str(text).ok()?;
            value.is_object().then_some(value)
        }
        _ => None,
    }
}

/// The setting of tmsh. A list of names needs a verb that its listing does not
/// have.
pub(crate) fn tmsh_setting(kind: &Kind, name: &str, change: &Change) -> Option<String> {
    let Change::Set(value) = change else {
        return None;
    };
    match (name, value) {
        _ if !is_http(kind) => None,
        ("encrypt-cookies", Value::List(names)) if !names.is_empty() => {
            let names: Vec<_> = names.iter().map(ToString::to_string).collect();
            let names = names.join(" ");
            Some(format!("{name} replace-all-with {{ {names} }}"))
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

        let text = text.replace("encrypt-cookies {", "fallback-status-codes {");
        let batch = tmsh::read_text(&text, "/", &read, "tmsh");
        let view = crate::assemble("east", batch, &crate::Read::key(key.clone())).unwrap();
        let seen = [(key.clone(), view.observation(&key).unwrap().clone())];
        let plan = bigip_planner::plan_with(&seen.into(), &delete, Some(crate::schema()));
        let why = &plan.irreversible[0].message;
        assert!(why.contains("fallback-status-codes has a list"), "{why}");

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
}

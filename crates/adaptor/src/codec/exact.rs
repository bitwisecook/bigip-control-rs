// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Secret values that the device does not keep as they are.

use bigip_call::secret::{self, SecretToken};
use bigip_call::{Delivery, Problem};
use bigip_object::ObjectRef;
use serde_json::Value as Json;

const CHANGED: [char; 2] = ['"', '\\'];

/// The secret fields that the device rewrites, by kind and field. On
/// 21.1.0.4 build 0.0.3 it puts a backslash before each double quote and
/// backslash of the value, for a write through REST and through tmsh. Add a
/// field only with evidence from a device: an LDAP monitor and the passphrase
/// of a client SSL profile keep the exact value.
const REWRITTEN: [(&str, &str); 2] = [
    ("ltm/monitor/http", "password"),
    ("ltm/monitor/https", "password"),
];

/// Refuses a value that the device would change. No readback shows this,
/// because the device gives the field only as encrypted text.
///
/// # Errors
/// `bigip.secret.invalid-value`, not sent. It names the characters that the
/// device changes, and never the value.
pub(super) fn check(
    key: &ObjectRef,
    field: &str,
    token: &SecretToken,
    value: &str,
) -> Result<(), Problem> {
    let kind = key.kind.path();
    if !REWRITTEN.contains(&(kind.as_str(), field)) || !value.contains(CHANGED) {
        return Ok(());
    }
    Err(secret::problem(
        "invalid_value",
        format!(
            "the value for {token} has a double quote or a backslash, and the device adds a \
             backslash before each one in {field} of {kind}, so the secret was not sent"
        ),
    )
    .target(key.to_string())
    .delivered(Delivery::NotSent))
}

/// Refuses a secret of a declaration with a double quote or a backslash. The
/// Declarative API answers 200 and puts a backslash before each one in the
/// password of an HTTPS monitor (LAB-74). No device has shown that it keeps
/// another secret of a declaration, so each field has this check. Add an
/// exception only with a readback of the exact value through a declaration.
///
/// # Errors
/// As [`check`].
pub(super) fn declared(pointer: &str, token: &SecretToken, value: &str) -> Result<(), Problem> {
    if !value.contains(CHANGED) {
        return Ok(());
    }
    Err(secret::problem(
        "invalid_value",
        format!(
            "the value for {token} in {pointer} has a double quote or a backslash, and the \
             Declarative API can store a different value, so the declaration was not sent"
        ),
    )
    .delivered(Delivery::NotSent))
}

/// Refuses an encrypted secret of an AS3 declaration with a double quote or a
/// backslash. BIG-IP adds a backslash before each one in the password of an HTTP
/// monitor, and no lab result shows that AS3 prevents this.
///
/// # Errors
/// As [`check`].
#[cfg(feature = "document-types")]
pub(super) fn as3(
    protected: &bigip_application::as3::deployment::Protected,
    value: &[u8],
) -> Result<(), Problem> {
    use bigip_application::as3::deployment::Form;
    if protected.form != Form::Ciphertext || !value.iter().any(|byte| matches!(byte, b'"' | b'\\'))
    {
        return Ok(());
    }
    Err(secret::problem(
        "invalid_value",
        format!(
            "the value for {} in {} has a double quote or a backslash, and BIG-IP can store \
             a different value, so the declaration was not sent",
            protected.token, protected.path
        ),
    )
    .delivered(Delivery::NotSent))
}

/// Refuses a Declarative Onboarding document that has a secret with a double
/// quote or a backslash. DO 1.47.0 accepts a double quote, or a backslash at the
/// end, with 202, and then rolls the task back (LAB-74). No device has shown
/// what it stores for another backslash.
///
/// # Errors
/// As [`check`].
pub(super) fn onboarding(document: &Json) -> Result<(), Problem> {
    match changed(document, "") {
        None => Ok(()),
        Some(pointer) => Err(secret::problem(
            "invalid_value",
            format!(
                "the secret in {pointer} has a double quote or a backslash, and Declarative \
                 Onboarding can fail on it, so the document was not sent"
            ),
        )
        .delivered(Delivery::NotSent)),
    }
}

/// The pointer of the first secret text with a character that can change.
fn changed(value: &Json, path: &str) -> Option<String> {
    match value {
        Json::Object(fields) => fields.iter().find_map(|(name, value)| {
            let path = format!("{path}/{}", name.replace('~', "~0").replace('/', "~1"));
            match value {
                Json::String(text) if secret::is_secret_field(name) => {
                    text.contains(CHANGED).then_some(path)
                }
                _ => changed(value, &path),
            }
        }),
        Json::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(index, item)| changed(item, &format!("{path}/{index}"))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_the_fields_that_the_device_rewrites_refuse_a_quote_or_a_backslash() {
        let token = SecretToken::new("probe-v1").unwrap();
        for (kind, field, rewritten) in [
            ("ltm/monitor/http", "password", true),
            ("ltm/monitor/https", "password", true),
            ("ltm/monitor/ldap", "password", false),
            ("ltm/profile/client-ssl", "passphrase", false),
        ] {
            let key = ObjectRef::new(kind, "/P/x");
            for (value, changed) in [(r#"a"b"#, true), (r"a\b", true), ("a'b;{$#[", false)] {
                let refused = check(&key, field, &token, value).is_err();
                assert_eq!(refused, rewritten && changed, "{kind} {value}");
            }
        }
    }

    #[test]
    fn each_secret_of_a_declaration_refuses_a_quote_or_a_backslash() {
        let token = SecretToken::new("probe")
            .unwrap()
            .with_version("1")
            .unwrap();
        for value in [r#"hunter"2"#, r"hunter\2", "hunter2\\"] {
            let refused = declared("/resources/0/properties/password", &token, value).unwrap_err();
            assert_eq!(refused.code, "bigip.secret.invalid-value");
            assert_eq!(refused.delivery, Delivery::NotSent);
            assert!(refused.message.contains("/resources/0/properties/password"));
            assert!(!refused.to_string().contains("hunter"));
        }
        assert!(declared("/x/password", &token, "hunter'2 {$[;").is_ok());
    }

    #[test]
    fn an_onboarding_document_is_searched_for_each_secret() {
        let with = |value: &str| {
            json!({"Common": {
                "class": "Tenant",
                "banner": {"text": r#"a "quoted" \ text"#},
                "auth": {"radius": {"servers": [{"secret": "plain"}, {"secret": value}]}},
            }})
        };
        for value in [r#"hunter"2"#, r"hunter\2", "hunter2\\"] {
            let refused = onboarding(&with(value)).unwrap_err();
            assert_eq!(refused.code, "bigip.secret.invalid-value");
            assert!(
                refused
                    .message
                    .contains("/Common/auth/radius/servers/1/secret")
            );
            assert!(!refused.to_string().contains("hunter"));
        }
        assert!(onboarding(&with("hunter'2 {$[;")).is_ok());
    }
}

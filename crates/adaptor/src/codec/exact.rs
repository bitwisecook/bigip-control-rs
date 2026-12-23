// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Secret values that the device does not keep as they are.

use bigip_call::secret::{self, SecretToken};
use bigip_call::{Delivery, Problem};
use bigip_object::ObjectRef;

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
    if !REWRITTEN.contains(&(kind.as_str(), field)) || !value.contains(['"', '\\']) {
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

#[cfg(test)]
mod tests {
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
}

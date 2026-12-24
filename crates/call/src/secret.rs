// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Tokens that stand for secrets in intents, plans and observations.
//!
//! A token says *which* secret a field uses, and never what its value is. There
//! are two forms:
//!
//! | Form | The agent |
//! |---|---|
//! | `{"secret": "checkout-probe"}` | Finds the name in a map that the user maintains in the agent |
//! | `{"source": "vault-prod", "secret": "kv/shop/probe#password"}` | Gives the text to the source with this name |
//!
//! The user also sets up each source in the [`SecretMap`] of the agent: its
//! kind, its address, and the identity that it uses, such as a Vault role or an
//! AWS IAM role. A plan has only the name of the source. Only the agent that writes to the device
//! gets the value, immediately before a write.
//!
//! An agent finds the fields to fill with [`tokens`]:
//!
//! ```
//! use bigip_call::secret;
//! use serde_json::json;
//!
//! let planned = json!({
//!     "username": "probe",
//!     "password": {"secret": "checkout-probe", "version": "12"},
//! });
//! let found = secret::tokens(&planned)?;
//! let (field, token) = &found[0];
//! assert_eq!(field, "/password");
//! assert_eq!((token.source(), token.reference()), (None, "checkout-probe"));
//!
//! // The agent puts the value in a copy that it sends and then discards.
//! let mut body = planned.clone();
//! if let Some(slot) = body.pointer_mut(field) {
//!     *slot = json!("the value from the store of the agent");
//! }
//! # Ok::<(), secret::TokenError>(())
//! ```

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

mod map;
pub use map::{MapError, Problem, Refusal, SecretLookup, SecretMap};

/// Says which secret an agent must get, without its value.
///
/// Two tokens are equal if they name the same version of the same secret.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "Fields")]
pub struct SecretToken {
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(rename = "secret")]
    reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    source: Option<String>,
    secret: String,
    version: Option<String>,
}

/// A part of a token is empty, is too long or has a character that is not
/// permitted.
///
/// The error does not have the text, because the text can be a value that is in
/// the wrong place.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum FormatError {
    /// The name of a secret or a source, or a version.
    #[error("a name or a version can have only letters, digits, '.', '_' and '-'")]
    Name,
    /// The text for a source.
    #[error("the text for a source must be one line, and cannot be an encrypted value")]
    Locator,
}

impl SecretToken {
    /// Names a secret that the map in the agent contains.
    ///
    /// # Errors
    /// Returns an error if the name is empty, is longer than 128 characters or
    /// has a character that is not permitted. The path of a store is not a
    /// name. Use [`SecretToken::at`] for a path.
    pub fn new(name: impl Into<String>) -> Result<Self, FormatError> {
        Ok(Self {
            source: None,
            reference: name_text(name.into())?,
            version: None,
        })
    }

    /// Gives the location of a secret in a source that the agent has.
    ///
    /// Only the source knows what the location means. It can be a path in
    /// Vault, the ARN of a secret in AWS or the URL of a secret in Azure.
    ///
    /// # Errors
    /// Returns an error if the source is not a correct name. Returns an error if
    /// the location is empty, is longer than 2048 characters, is more than one
    /// line or is a value that BIG-IP encrypted.
    pub fn at(source: impl Into<String>, location: impl Into<String>) -> Result<Self, FormatError> {
        let reference = location.into();
        if reference.is_empty()
            || reference.len() > 2048
            || reference.chars().any(char::is_control)
            || reference.starts_with("$M$")
        {
            return Err(FormatError::Locator);
        }
        Ok(Self {
            source: Some(name_text(source.into())?),
            reference,
            version: None,
        })
    }

    /// Selects one version. Only the agent knows what the version means.
    ///
    /// # Errors
    /// Returns an error if the version is not correct, as for the name in
    /// [`SecretToken::new`].
    pub fn with_version(self, version: impl Into<String>) -> Result<Self, FormatError> {
        Ok(Self {
            version: Some(name_text(version.into())?),
            ..self
        })
    }

    /// Returns the name of the source. If it is `None`, the reference is a name
    /// in the map of the agent.
    #[must_use]
    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }

    /// Returns the name of the secret, or its location in the source.
    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    /// Returns the version, if the intent selects one.
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }
}

impl fmt::Display for SecretToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.reference)?;
        if let Some(source) = &self.source {
            write!(formatter, " in {source}")?;
        }
        match &self.version {
            Some(version) => write!(formatter, " version {version}"),
            None => Ok(()),
        }
    }
}

impl TryFrom<Fields> for SecretToken {
    type Error = FormatError;

    fn try_from(fields: Fields) -> Result<Self, FormatError> {
        let token = match fields.source {
            Some(source) => Self::at(source, fields.secret)?,
            None => Self::new(fields.secret)?,
        };
        match fields.version {
            Some(version) => token.with_version(version),
            None => Ok(token),
        }
    }
}

fn name_text(text: String) -> Result<String, FormatError> {
    let permitted = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
    if text.is_empty() || text.len() > 128 || !text.bytes().all(permitted) {
        return Err(FormatError::Name);
    }
    Ok(text)
}

/// A secret that is not in the form of a token, or is in the wrong field.
///
/// The error has the field and never its value.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum TokenError {
    /// The field contains a value.
    #[error("{0} contains a secret value. Use a token such as {{\"secret\": \"name\"}}")]
    Value(String),
    /// The field contains a token that is not correct.
    #[error(
        "{0} contains an incorrect token. Use {{\"secret\": \"name\"}}, or add a source to give a location"
    )]
    Token(String),
    /// BIG-IP does not protect the content of this field.
    #[error("{0} cannot contain a secret, because it is not a field for one")]
    Field(String),
}

/// The problem of a secret, from its reason, as the bindings give it: the
/// code is `bigip.secret.` and the reason with hyphens, such as
/// `bigip.secret.not-allowed`. A reason that is not known is `invalid`. An
/// effect in doubt is not a class: execution gives it as an outcome.
#[must_use]
pub fn problem(reason: &str, message: impl Into<String>) -> crate::Problem {
    use crate::Class;
    let class = match reason {
        "no_resolver" | "not_found" => Class::MissingInput,
        "not_allowed" => Class::Denied,
        "resolver_failed" => Class::Unavailable,
        "refused" => Class::Refused,
        "not_encrypted" => Class::Integrity,
        _ => Class::Invalid,
    };
    crate::Problem::new(
        class,
        &format!("bigip.secret.{}", reason.replace('_', "-")),
        message,
    )
}

impl TokenError {
    /// Returns the code that every language binding gives.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Value(_) => "invalid_value",
            Self::Token(_) | Self::Field(_) => "invalid_token",
        }
    }
}

/// Returns each token in the fields of an object, with the JSON pointer of its
/// field.
///
/// The name of a field shows if it is for a secret, for example `password`,
/// `passphrase` or `cookieEncryptionPassphrase`. A field for a certificate or a
/// key can contain a token or the path of an object. This does not examine text
/// such as the source of an iRule.
///
/// # Errors
/// Returns an error if a field for a secret contains a value, also if the
/// device encrypted that value. Returns an error if a token is not correct or is
/// in a field that is not for a secret.
pub fn tokens(fields: &Value) -> Result<Vec<(String, SecretToken)>, TokenError> {
    let found = find(fields)?;
    match found.value {
        Some(field) => Err(TokenError::Value(field)),
        None => Ok(found.tokens),
    }
}

/// The secrets in a change that a caller gives directly to a driver.
#[derive(Clone, Debug, Default)]
pub struct Secrets {
    /// Each token, with the JSON pointer of its field.
    pub tokens: Vec<(String, SecretToken)>,
    /// The first field that has a value in place of a token.
    pub value: Option<String>,
}

/// Returns each token as [`tokens`] does, but also accepts a value. A plan must
/// not contain one, but the caller of a driver can supply it.
///
/// # Errors
/// Returns an error if a token is not correct or is in a field that is not for a
/// secret.
pub fn find(fields: &Value) -> Result<Secrets, TokenError> {
    let mut found = Secrets::default();
    collect(fields, "", &mut found)?;
    Ok(found)
}

fn collect(value: &Value, path: &str, found: &mut Secrets) -> Result<(), TokenError> {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                let path = format!("{path}/{}", name.replace('~', "~0").replace('/', "~1"));
                field(name, value, path, found)?;
            }
        }
        Value::Array(items) => {
            for (index, value) in items.iter().enumerate() {
                collect(value, &format!("{path}/{index}"), found)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn field(name: &str, value: &Value, path: String, found: &mut Secrets) -> Result<(), TokenError> {
    let secret = is_secret_field(name);
    match value {
        Value::Object(fields) if secret || is_token(fields) => {
            if !can_be_secret(name) && !is_key_material(name) {
                return Err(TokenError::Field(path));
            }
            // The error of `serde` can contain the value, so it is not used.
            match serde_json::from_value(value.clone()) {
                Ok(token) => found.tokens.push((path, token)),
                Err(_) => return Err(TokenError::Token(path)),
            }
        }
        Value::Null if secret => {}
        Value::String(text) if secret && matches!(text.as_str(), "" | "none") => {}
        _ if secret => _ = found.value.get_or_insert(path),
        Value::String(text) if is_key_material(name) && text.contains("PRIVATE KEY") => {
            found.value.get_or_insert(path);
        }
        _ => collect(value, &path, found)?,
    }
    Ok(())
}

/// The native, tmsh and binding names of a field have the same letters.
fn letters(name: &str) -> String {
    name.chars()
        .filter(|character| !matches!(character, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Returns true if a field or an option with this name is for a secret.
///
/// Do not put its value on a command line, in an error or in a log. The name can
/// be in the style of REST, tmsh or a binding.
#[must_use]
pub fn is_secret_field(name: &str) -> bool {
    const ENDINGS: [&str; 7] = [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "hmac",
        "privatekey",
        "sharedkey",
    ];
    // Many other names with these endings are for a setting or a link, such as
    // `generateRefreshToken`.
    const NAMES: [&str; 23] = [
        "accesskey",
        "apiauthkey",
        "apikey",
        "authkey",
        "awssecretkey",
        "bindpw",
        "clientjwekey",
        "clientsidekey",
        "communityname",
        "controlkey",
        "cookiekey",
        "customerkey",
        "encryptionkey",
        "encryptkey",
        "hpkekey",
        "jwtrefreshtokenenckey",
        "masterkey",
        "mdmtoken",
        "restrictedkey",
        "snmpcommunity",
        "symunitkey",
        "token",
        "trapcommunity",
    ];
    let name = letters(name);
    // `preshared-key-encrypted` is the same secret as the device encrypts it.
    let name = name.strip_suffix("encrypted").unwrap_or(&name);
    NAMES.contains(&name) || ENDINGS.iter().any(|ending| name.ends_with(ending))
}

/// Returns true if a field of a kind is for a secret, by the path of the kind,
/// such as `sys/snmp/communities`. It knows also the names that are a secret in
/// some kinds only: the community of SNMP is a password, and that of BGP is not.
#[must_use]
pub fn is_secret(kind: &str, field: &str) -> bool {
    is_secret_field(field)
        || match letters(field).as_str() {
            "community" => kind.contains("snmp"),
            "key" => matches!(kind, "sys/dynad/key" | "sys dynad key"),
            "registrationkey" | "addonkeys" => matches!(kind, "sys/license" | "sys license"),
            _ => false,
        }
}

/// Returns true if a field with this name is a secret in one kind at least. Use
/// it to hide a value in text that has no kind.
#[must_use]
pub fn can_be_secret(field: &str) -> bool {
    is_secret_field(field) || letters(field) == "community"
}

/// Returns true if the value of a database variable, `sys/db`, is a secret.
///
/// `text` says if the range of the variable permits any text, and is `None`
/// when no source gave the range. A number or a switch about passwords is no
/// secret.
#[must_use]
pub fn is_secret_variable(name: &str, text: Option<bool>) -> bool {
    const SECRETS: [&str; 5] = [
        "config.auditing.forward.sharedsecret",
        "configsync.password",
        "license.registrationkey",
        "proxy.password",
        "security.configpassword",
    ];
    // The other names of 21.1.0.4 with one of the words below.
    const SETTINGS: [&str; 15] = [
        "password.dcredit",
        "password.difok",
        "password.lcredit",
        "password.maxdays",
        "password.maxloginfailures",
        "password.mindays",
        "password.minlen",
        "password.ocredit",
        "password.remember",
        "password.ucredit",
        "password.unlock_time",
        "password.warndays",
        "pvasyncookies.secretupdate.interval",
        "users.remoteauth.enforcepasswordpolicy",
        "users.strictpasswords",
    ];
    let name = name.to_lowercase();
    SECRETS.contains(&name.as_str())
        || ["password", "secret", "passphrase"]
            .iter()
            .any(|word| name.contains(word))
            && text.unwrap_or(!SETTINGS.contains(&name.as_str()))
}

fn is_key_material(name: &str) -> bool {
    matches!(
        letters(name).as_str(),
        "certificate" | "cert" | "key" | "chain"
    )
}

fn is_token(fields: &Map<String, Value>) -> bool {
    let known = |key: &String| matches!(key.as_str(), "source" | "secret" | "version");
    fields.contains_key("secret") && fields.keys().all(known)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const VALUE: &str = "sentinel hunter2";

    fn fault(fields: &Value) -> TokenError {
        let error = tokens(fields).unwrap_err();
        assert!(!format!("{error} {error:?}").contains("hunter2"));
        error
    }

    #[test]
    fn a_token_has_its_field_and_can_come_from_any_naming_style() {
        let fields = json!({
            "password": {"secret": "probe"},
            "cookieEncryptionPassphrase": {"secret": "cookie", "version": "v2"},
            "encrypt-cookie-secret": {"secret": "cookie.old"},
            "certificate": {"secret": "checkout-tls"},
            "certKeyChain": [{"key": "/Common/a.key", "passphrase": {"secret": "pass"}}],
            "a/b": {"shared_key": {"secret": "peer"}},
            "passphrase": {"source": "vault-prod", "secret": "kv/shop/key#pass", "version": "3"},
            "secret": {"source": "aws", "secret": "arn:aws:secretsmanager:eu-west-2:1:secret:x"},
        });
        let community = json!({"community": {"secret": "snmp"}});
        assert_eq!(tokens(&community).unwrap().len(), 1);
        let found = tokens(&fields).unwrap();
        let names: Vec<_> = found
            .iter()
            .map(|(field, token)| {
                assert_eq!(fields.pointer(field), Some(&json!(token)));
                token.to_string()
            })
            .collect();
        assert_eq!(names.len(), 8);
        for name in [
            "probe",
            "cookie version v2",
            "checkout-tls",
            "pass",
            "peer",
            "kv/shop/key#pass in vault-prod version 3",
        ] {
            assert!(names.iter().any(|found| found == name), "{name}");
        }
    }

    #[test]
    fn a_field_for_a_token_is_secret_and_a_setting_about_one_is_not() {
        for name in [
            "token",
            "mdmToken",
            "mdm-token",
            "customerKey",
            "customer-key",
            "bind-pw",
            "aws-secret-key",
            "encryptKey",
            "auth-key-encrypted",
            "preshared-key-encrypted",
            "privacyPasswordEncrypted",
        ] {
            assert!(is_secret_field(name), "{name}");
        }
        for name in [
            "generateRefreshToken",
            "reuse-access-token",
            "userAgentToken",
            "key",
            "signing-key",
            "aws-access-key",
            "encrypted",
        ] {
            assert!(!is_secret_field(name), "{name}");
        }
    }

    #[test]
    fn a_community_is_secret_for_snmp_only() {
        assert!(is_secret("ltm/monitor/snmp-dca", "community"));
        assert!(is_secret("sys snmp traps", "community"));
        assert!(!is_secret("net/routing/route-map/entries", "community"));
        assert!(is_secret("sys/dynad/key", "key") && !is_secret("ltm/persistence", "key"));
        assert!(can_be_secret("community") && !can_be_secret("communities"));
    }

    #[test]
    fn a_variable_is_secret_by_its_name_and_its_range() {
        for (name, text, secret) in [
            ("ConfigSync.Password", Some(true), true),
            ("license.registrationkey", None, true),
            ("later.passphrase", Some(true), true),
            ("later.passphrase", None, true),
            ("later.password.days", Some(false), false),
            ("password.minlen", None, false),
            ("Users.StrictPasswords", None, false),
            ("ui.advisory.text", Some(true), false),
        ] {
            assert_eq!(is_secret_variable(name, text), secret, "{name}");
        }
    }

    #[test]
    fn a_secret_field_refuses_a_value_and_permits_no_value() {
        for value in [
            json!(VALUE),
            json!("$M$Ab$hunter2"),
            json!(7),
            json!([VALUE]),
        ] {
            let error = fault(&json!({"monitor": {"password": value}}));
            assert_eq!(error, TokenError::Value("/monitor/password".into()));
        }
        let pem = format!("-----BEGIN PRIVATE KEY-----\n{VALUE}");
        assert_eq!(
            fault(&json!({"key": pem})),
            TokenError::Value("/key".into())
        );
        for value in [json!(null), json!(""), json!("none")] {
            assert_eq!(tokens(&json!({"password": value})), Ok(Vec::new()));
        }
        let path = json!({"key": "/Common/a.key", "username": "probe", "passwordless": true});
        assert_eq!(tokens(&path), Ok(Vec::new()));
    }

    #[test]
    fn a_token_that_is_not_correct_is_refused_without_its_text() {
        for token in [
            json!({"secret": VALUE}),
            json!({"secret": "kv/shop/hunter2"}),
            json!({"secret": ""}),
            json!({"secret": "probe", "version": VALUE}),
            json!({"secret": "probe", "value": VALUE}),
            json!({"source": VALUE, "secret": "kv/shop/probe"}),
            json!({"source": "vault", "secret": "line\nhunter2"}),
            json!({"source": "vault", "secret": "$M$Ab$hunter2"}),
            json!({"secret": {"hunter2": 1}}),
            json!({"hunter2": 1}),
        ] {
            let error = fault(&json!({"password": token}));
            assert_eq!(error, TokenError::Token("/password".into()));
        }
        assert_eq!(SecretToken::new("a".repeat(129)), Err(FormatError::Name));
    }

    #[test]
    fn a_token_is_refused_where_the_device_does_not_protect_it() {
        let error = fault(&json!({"source": {"secret": "api-key"}}));
        assert_eq!(error, TokenError::Field("/source".into()));
        let error = fault(&json!({"radius": [{"secret": VALUE}]}));
        assert_eq!(error, TokenError::Value("/radius/0/secret".into()));
    }
}

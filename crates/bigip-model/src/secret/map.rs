// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{SecretToken, name_text};

/// Says where an agent gets each secret, and which application can use it.
///
/// The user maintains the map in the agent, and it contains no secret value. The
/// planner and the orchestrator do not need it. The usual form is TOML:
///
/// ```
/// use bigip_model::secret::{SecretMap, SecretToken};
///
/// let map: SecretMap = r#"
///     [sources.vault-prod]
///     kind = "vault"
///     address = "https://vault.shop.example:8200"
///     role = "bigip-west"
///     allow = [{ application = "shop", locations = ["kv/shop/*"] }]
///
///     [secrets.checkout-probe]
///     source = "vault-prod"
///     secret = "kv/shop/probe#password"
/// "#.parse()?;
///
/// let named = map.lookup("shop", &SecretToken::new("checkout-probe")?)?;
/// assert_eq!((named.kind.as_str(), named.location.as_str()), ("vault", "kv/shop/probe#password"));
/// assert_eq!(named.settings["role"], "bigip-west");
///
/// let other = SecretToken::at("vault-prod", "kv/bank/api#key")?;
/// assert_eq!(map.lookup("shop", &other).unwrap_err().reason(), "not_allowed");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// A **source** has a `kind`, which selects the resolver that gets the value. It
/// also has an `allow` list. All its other fields are settings for that
/// resolver. A setting is text, a number, `true` or `false`, and the resolver
/// gets it as text.
///
/// Without an entry in `allow`, no application can use the source. In an entry,
/// `*` agrees with any text, also with `/`.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "Value")]
pub struct SecretMap {
    sources: BTreeMap<String, Source>,
    secrets: BTreeMap<String, SecretToken>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
struct Source {
    kind: String,
    allow: Vec<Allow>,
    #[serde(flatten)]
    settings: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
struct Allow {
    application: String,
    locations: Vec<String>,
}

/// What a resolver needs to get one secret.
///
/// Without a [`SecretMap`], the location is the text of the token, and the kind,
/// the settings and the application are empty.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[non_exhaustive]
pub struct SecretLookup {
    /// The name of the source in the token or in the map, or empty text.
    pub source: String,
    /// The kind of the source in the map, such as `vault`.
    pub kind: String,
    /// The other fields of the source in the map, such as its address and role.
    pub settings: BTreeMap<String, String>,
    /// Where the secret is, such as its path in a store or its name.
    pub location: String,
    /// The version to get. `None` lets the store select it.
    pub version: Option<String>,
    /// The application that uses the secret.
    pub application: String,
}

/// Looks up the text of the token itself, without a map.
impl From<&SecretToken> for SecretLookup {
    fn from(token: &SecretToken) -> Self {
        Self {
            source: token.source().unwrap_or_default().into(),
            kind: String::new(),
            settings: BTreeMap::new(),
            location: token.reference().into(),
            version: token.version().map(Into::into),
            application: String::new(),
        }
    }
}

/// A secret map is not correct.
///
/// The error gives the position and never the text there, because a user can put
/// the value of a secret in the wrong place.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum MapError {
    /// The text is not TOML.
    #[error("line {line} of the secret map is not correct TOML: {problem}")]
    Syntax {
        /// The line, from 1.
        line: usize,
        /// The problem, as text for people.
        problem: String,
    },
    /// A field has a problem.
    #[error("{field} in the secret map {problem}")]
    Field {
        /// The path of the field, such as `sources.vault-prod.kind`.
        field: String,
        /// The problem.
        problem: Problem,
    },
}

/// The problem with a field of a [`SecretMap`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Problem {
    /// The field is necessary.
    Missing,
    /// The map has no such field.
    Unknown,
    /// The field has a value of the wrong type.
    Type(&'static str),
    /// The name of a source, a secret or a version has a character that is not
    /// permitted.
    Name,
    /// The location of a secret is not correct.
    Location,
    /// The map has no source with this name.
    NoSource,
    /// The source does not permit this location for any application.
    NotAllowed,
    /// The field can contain the value of a secret.
    Secret,
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => formatter.write_str("is necessary"),
            Self::Unknown => formatter.write_str("is not a known field"),
            Self::Type(expected) => write!(formatter, "must be {expected}"),
            Self::Name => {
                formatter.write_str("must have only letters, digits, '.', '_' and '-' in its name")
            }
            Self::Location => formatter.write_str("is not a correct location"),
            Self::NoSource => formatter.write_str("is not the name of a source in the map"),
            Self::NotAllowed => {
                formatter.write_str("is a location that its source permits for no application")
            }
            Self::Secret => formatter.write_str(
                "can contain a secret value. The map must not contain one. Use the name of a file \
                 or of an environment variable, in a field that ends in _file or _env",
            ),
        }
    }
}

/// The map does not permit a lookup.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum Refusal {
    /// The map has no secret with this name.
    #[error("the secret map has no secret {0}")]
    UnknownSecret(SecretToken),
    /// The map has no source with this name.
    #[error("the secret map has no source for {0}")]
    UnknownSource(SecretToken),
    /// The location has a part that a store could resolve to another location.
    #[error("{0} has a location with an empty, '.' or '..' part")]
    Location(SecretToken),
    /// The `allow` list of the source does not have this application with this
    /// location.
    #[error("the application {application} is not permitted to use {token}")]
    NotAllowed {
        /// The application of the plan.
        application: String,
        /// The token in the plan.
        token: SecretToken,
    },
}

impl Refusal {
    /// Returns the code that every language binding gives.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::UnknownSecret(_) => "unknown_secret",
            Self::UnknownSource(_) => "unknown_source",
            Self::Location(_) => "invalid_location",
            Self::NotAllowed { .. } => "not_allowed",
        }
    }
}

impl SecretMap {
    /// Finds the source and the location of a token.
    ///
    /// This does not connect to the source. Thus it does not show that the
    /// secret exists.
    ///
    /// # Errors
    /// Returns an error if the map has no such source or secret, or if its
    /// source does not permit the location for this application.
    pub fn lookup(&self, application: &str, token: &SecretToken) -> Result<SecretLookup, Refusal> {
        let found = match token.source() {
            Some(_) => token,
            None => self
                .secrets
                .get(token.reference())
                .ok_or_else(|| Refusal::UnknownSecret(token.clone()))?,
        };
        let (name, source) = found
            .source()
            .and_then(|name| self.sources.get_key_value(name))
            .ok_or_else(|| Refusal::UnknownSource(token.clone()))?;
        let location = found.reference();
        if !is_direct(location) {
            return Err(Refusal::Location(token.clone()));
        }
        let permitted = source.allow.iter().any(|allow| {
            matches(&allow.application, application)
                && allow.locations.iter().any(|rule| matches(rule, location))
        });
        if !permitted {
            return Err(Refusal::NotAllowed {
                application: application.into(),
                token: token.clone(),
            });
        }
        Ok(SecretLookup {
            source: name.clone(),
            kind: source.kind.clone(),
            settings: source.settings.clone(),
            location: location.into(),
            version: token.version().or(found.version()).map(Into::into),
            application: application.into(),
        })
    }

    /// Returns the name and the kind of each source.
    pub fn sources(&self) -> impl Iterator<Item = (&str, &str)> {
        self.sources
            .iter()
            .map(|(name, source)| (name.as_str(), source.kind.as_str()))
    }

    /// Returns the names of the secrets, which a token can use without a source.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.secrets.keys().map(String::as_str)
    }
}

impl FromStr for SecretMap {
    type Err = MapError;

    fn from_str(text: &str) -> Result<Self, MapError> {
        let table: Map<String, Value> = toml::from_str(text).map_err(|error| MapError::Syntax {
            line: error
                .span()
                .and_then(|span| text.get(..span.start))
                .map_or(1, |before| before.matches('\n').count() + 1),
            // The display text of this error also has the line, which can
            // contain a secret.
            problem: error.message().into(),
        })?;
        Value::Object(table).try_into()
    }
}

/// Accepts the TOML text of a map, or the JSON form of its fields.
impl TryFrom<Value> for SecretMap {
    type Error = MapError;

    fn try_from(value: Value) -> Result<Self, MapError> {
        if let Value::String(text) = value {
            return text.parse();
        }
        let mut fields = Fields::new(String::new(), value)?;
        let sources = fields
            .table("sources")?
            .into_iter()
            .map(|(name, value)| Ok((fields.name("sources", &name)?, source(&name, value)?)))
            .collect::<Result<BTreeMap<_, _>, MapError>>()?;
        let secrets = fields
            .table("secrets")?
            .into_iter()
            .map(|(name, value)| {
                let token = secret(&name, value, &sources)?;
                Ok((fields.name("secrets", &name)?, token))
            })
            .collect::<Result<_, MapError>>()?;
        fields.end()?;
        Ok(Self { sources, secrets })
    }
}

fn source(name: &str, value: Value) -> Result<Source, MapError> {
    let mut fields = Fields::new(format!("sources.{name}"), value)?;
    let kind = fields.text("kind")?;
    let allow = fields
        .list("allow")?
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let mut fields = Fields::new(format!("sources.{name}.allow[{index}]"), value)?;
            let application = fields.text("application")?;
            let locations = fields
                .list("locations")?
                .into_iter()
                .map(|value| match value {
                    Value::String(text) if !text.is_empty() => Ok(text),
                    _ => Err(fields.error("locations", Problem::Type("a list of text"))),
                })
                .collect::<Result<_, _>>()?;
            fields.end()?;
            Ok(Allow {
                application,
                locations,
            })
        })
        .collect::<Result<_, MapError>>()?;
    let settings = std::mem::take(&mut fields.values)
        .into_iter()
        .map(|(name, value)| {
            let text = match value {
                Value::String(text) => text,
                Value::Bool(_) | Value::Number(_) => value.to_string(),
                _ => return Err(fields.error(&name, Problem::Type("text, a number or a Boolean"))),
            };
            if can_be_secret(&name, &text) {
                return Err(fields.error(&name, Problem::Secret));
            }
            Ok((name, text))
        })
        .collect::<Result<_, _>>()?;
    Ok(Source {
        kind,
        allow,
        settings,
    })
}

fn secret(
    name: &str,
    value: Value,
    sources: &BTreeMap<String, Source>,
) -> Result<SecretToken, MapError> {
    let mut fields = Fields::new(format!("secrets.{name}"), value)?;
    let source_name = fields.text("source")?;
    let location = fields.text("secret")?;
    let version = fields.optional_text("version")?;
    fields.end()?;
    let source = sources
        .get(&source_name)
        .ok_or_else(|| fields.error("source", Problem::NoSource))?;
    let token = SecretToken::at(source_name, location)
        .ok()
        .filter(|token| is_direct(token.reference()))
        .ok_or_else(|| fields.error("secret", Problem::Location))?;
    let permitted = source
        .allow
        .iter()
        .flat_map(|allow| &allow.locations)
        .any(|rule| matches(rule, token.reference()));
    if !permitted {
        return Err(fields.error("secret", Problem::NotAllowed));
    }
    match version {
        Some(version) => token
            .with_version(version)
            .map_err(|_| fields.error("version", Problem::Name)),
        None => Ok(token),
    }
}

/// The fields of one table that the map did not use yet.
struct Fields {
    path: String,
    values: Map<String, Value>,
}

impl Fields {
    fn new(path: String, value: Value) -> Result<Self, MapError> {
        match value {
            Value::Object(values) => Ok(Self { path, values }),
            _ => Err(MapError::Field {
                field: if path.is_empty() {
                    "the first level".into()
                } else {
                    path
                },
                problem: Problem::Type("a table"),
            }),
        }
    }

    fn error(&self, name: &str, problem: Problem) -> MapError {
        let field = if self.path.is_empty() {
            name.into()
        } else {
            format!("{}.{name}", self.path)
        };
        MapError::Field { field, problem }
    }

    fn name(&self, table: &str, name: &str) -> Result<String, MapError> {
        name_text(name.into()).map_err(|_| self.error(&format!("{table}.{name}"), Problem::Name))
    }

    fn table(&mut self, name: &str) -> Result<Map<String, Value>, MapError> {
        match self.values.remove(name) {
            None => Ok(Map::new()),
            Some(Value::Object(values)) => Ok(values),
            Some(_) => Err(self.error(name, Problem::Type("a table"))),
        }
    }

    fn list(&mut self, name: &str) -> Result<Vec<Value>, MapError> {
        match self.values.remove(name) {
            None => Ok(Vec::new()),
            Some(Value::Array(values)) => Ok(values),
            Some(_) => Err(self.error(name, Problem::Type("a list"))),
        }
    }

    fn optional_text(&mut self, name: &str) -> Result<Option<String>, MapError> {
        match self.values.remove(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if !text.is_empty() => Ok(Some(text)),
            Some(_) => Err(self.error(name, Problem::Type("text that is not empty"))),
        }
    }

    fn text(&mut self, name: &str) -> Result<String, MapError> {
        self.optional_text(name)?
            .ok_or_else(|| self.error(name, Problem::Missing))
    }

    fn end(&self) -> Result<(), MapError> {
        match self.values.keys().next() {
            Some(name) => Err(self.error(name, Problem::Unknown)),
            None => Ok(()),
        }
    }
}

/// A source gets its own credentials from its environment, because the map can
/// be in version control.
fn can_be_secret(name: &str, text: &str) -> bool {
    let plain: String = name
        .chars()
        .filter(|character| !matches!(character, '-' | '_'))
        .collect::<String>()
        .to_ascii_lowercase();
    let is_reference = plain.ends_with("file") || plain.ends_with("env");
    let names_secret = [
        "secret",
        "passw",
        "passphrase",
        "token",
        "credential",
        "privatekey",
    ]
    .iter()
    .any(|word| plain.contains(word));
    // The account can be in a URL, as in https://user:password@vault.example.
    let has_account = text.split_once("://").is_some_and(|(_, rest)| {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        host.contains('@')
    });
    (names_secret && !is_reference) || has_account || text.starts_with("$M$")
}

/// Returns false if a store can read the location as another one. For example,
/// `kv/shop/../bank` agrees with the rule `kv/shop/*`.
fn is_direct(location: &str) -> bool {
    let plain = location
        .to_ascii_lowercase()
        .replace("%2e", ".")
        .replace("%2f", "/")
        .replace("%5c", "/")
        .replace('\\', "/");
    // A URL has an empty part after its scheme.
    let path = plain.split_once("://").map_or(&*plain, |(_, rest)| rest);
    !path
        .split(['/', '#', '?'])
        .any(|part| matches!(part, "" | "." | ".."))
}

fn matches(rule: &str, text: &str) -> bool {
    let Some((prefix, mut rest)) = rule.split_once('*') else {
        return rule == text;
    };
    let Some(mut text) = text.strip_prefix(prefix) else {
        return false;
    };
    while let Some((part, next)) = rest.split_once('*') {
        let Some(found) = text.find(part) else {
            return false;
        };
        text = &text[found + part.len()..];
        rest = next;
    }
    text.ends_with(rest)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const MAP: &str = r#"
        [sources.vault-prod]
        kind = "vault"
        address = "https://vault.shop.example:8200"
        role = "bigip-west"
        timeout = 5
        token_file = "/run/vault-token"
        allow = [{ application = "shop", locations = ["kv/shop/*", "pki/web"] }]

        [sources.aws-prod]
        kind = "aws"
        allow = [{ application = "*", locations = ["arn:aws:secretsmanager:*:secret:shop/*"] }]

        [sources.closed]
        kind = "vault"

        [secrets.checkout-probe]
        source = "vault-prod"
        secret = "kv/shop/probe#password"
        version = "3"
    "#;

    fn map() -> SecretMap {
        MAP.parse().unwrap()
    }

    fn at(source: &str, location: &str) -> SecretToken {
        SecretToken::at(source, location).unwrap()
    }

    #[test]
    fn a_name_and_a_location_give_the_same_source() {
        let named = SecretToken::new("checkout-probe").unwrap();
        let found = map().lookup("shop", &named).unwrap();
        assert_eq!(found.location, "kv/shop/probe#password");
        assert_eq!(found.version.as_deref(), Some("3"));
        assert_eq!(found.settings["timeout"], "5");
        assert!(!found.settings.contains_key("allow"));

        let newer = named.with_version("4").unwrap();
        let found = map().lookup("shop", &newer).unwrap();
        assert_eq!(found.version.as_deref(), Some("4"));

        let direct = at("vault-prod", "kv/shop/probe#password");
        assert_eq!(map().lookup("shop", &direct).unwrap().version, None);
    }

    #[test]
    fn a_lookup_needs_a_permission() {
        let reason = |application: &str, token: &SecretToken| {
            map().lookup(application, token).unwrap_err().reason()
        };
        let named = SecretToken::new("checkout-probe").unwrap();
        assert_eq!(reason("bank", &named), "not_allowed");
        assert_eq!(
            reason("shop", &at("closed", "kv/shop/probe")),
            "not_allowed"
        );
        assert_eq!(
            reason("shop", &at("vault-prod", "kv/bank/probe")),
            "not_allowed"
        );
        assert_eq!(reason("shop", &at("vault-prod", "pki/web2")), "not_allowed");
        assert_eq!(
            reason("shop", &at("other", "kv/shop/probe")),
            "unknown_source"
        );
        assert_eq!(
            reason("shop", &SecretToken::new("other").unwrap()),
            "unknown_secret"
        );
        let arn = "arn:aws:secretsmanager:eu-west-1:123456789012:secret:shop/probe";
        assert!(map().lookup("bank", &at("aws-prod", arn)).is_ok());
        assert_eq!(
            reason("bank", &at("aws-prod", &arn.replace("shop", "bank"))),
            "not_allowed"
        );
    }

    #[test]
    fn a_location_cannot_go_up() {
        for location in [
            "kv/shop/../bank/api",
            "kv/shop/./probe",
            "kv/shop//probe",
            "kv/shop/%2E%2e/bank/api",
            "kv/shop/..%2fbank/api",
            "kv/shop/..\\bank/api",
            "kv/shop/..#password",
            "kv/shop/",
        ] {
            let refusal = map()
                .lookup("shop", &at("vault-prod", location))
                .unwrap_err();
            assert_eq!(refusal.reason(), "invalid_location", "{location}");
        }
        assert!(is_direct("https://shop.vault.example/secrets/probe"));
        assert!(is_direct("kv/shop/probe..old"));
    }

    #[test]
    fn an_error_has_the_position_and_not_the_text() {
        let source = "[sources.s]\nkind = \"vault\"\nallow = [{ application = \"a\", locations = [\"x\"] }]\n";
        let secret = "[secrets.n]\nsource = \"s\"\n";
        for (text, position) in [
            ("[sources.s]\nkind = hunter2".into(), "line 2"),
            ("[sources.s]\nkind = \"hunter2".into(), "line 2"),
            ("hunter2".into(), "line 1"),
            ("sources = \"hunter2\"".into(), "sources in"),
            (
                "[sources.s]\naddress = \"hunter2\"".into(),
                "sources.s.kind in",
            ),
            (format!("{source}token = \"hunter2\""), "sources.s.token in"),
            (
                format!("{source}secret_id = \"hunter2\""),
                "sources.s.secret_id in",
            ),
            (
                format!("{source}address = \"https://me:hunter2@vault/\""),
                "sources.s.address in",
            ),
            (
                format!("{source}key = \"$M$ab$hunter2\""),
                "sources.s.key in",
            ),
            (format!("{source}key = [\"hunter2\"]"), "sources.s.key in"),
            (format!("{source}key = 2026-12-16"), "sources.s.key in"),
            (format!("{source}{secret}"), "secrets.n.secret in"),
            (
                format!("{source}{secret}secret = \"hunter2\""),
                "secrets.n.secret in",
            ),
            (
                format!("{source}{secret}secret = \"x\"\nversion = \"hunter2 x\""),
                "secrets.n.version in",
            ),
            (
                format!("{source}{secret}secret = \"x\"\nvalue = \"hunter2\""),
                "secrets.n.value in",
            ),
            (
                "[secrets.n]\nsource = \"hunter2\"\nsecret = \"x\"".into(),
                "secrets.n.source in",
            ),
            (
                format!(
                    "{source}{secret}secret = \"x\"\n[\"secrets\".\"a b\"]\nsource = \"s\"\nsecret = \"x\""
                ),
                "secrets.a b in",
            ),
            ("value = \"hunter2\"".into(), "value in"),
        ] {
            let error = text.parse::<SecretMap>().expect_err(&text);
            let message = format!("{error} {error:?}");
            assert!(!message.contains("hunter2"), "{message}");
            assert!(message.starts_with(position), "{position}: {message}");
        }
    }

    #[test]
    fn the_json_form_gives_the_same_map() {
        let encoded = serde_json::to_value(map()).unwrap();
        assert_eq!(encoded["sources"]["vault-prod"]["role"], "bigip-west");
        assert_eq!(serde_json::from_value::<SecretMap>(encoded).unwrap(), map());
        assert_eq!(
            serde_json::from_value::<SecretMap>(json!(MAP)).unwrap(),
            map()
        );
        assert_eq!(
            serde_json::from_value::<SecretMap>(json!({})).unwrap(),
            SecretMap::default()
        );
        assert!(map().sources().eq([
            ("aws-prod", "aws"),
            ("closed", "vault"),
            ("vault-prod", "vault")
        ]));
        assert!(map().names().eq(["checkout-probe"]));
    }

    #[test]
    fn a_star_agrees_with_any_text() {
        for (rule, text, expected) in [
            ("*", "", true),
            ("a*", "a", true),
            ("a*c", "abc", true),
            ("a*c", "ab", false),
            ("ab*b", "ab", false),
            ("a*b*c", "a-c-b-c", true),
            ("a*b*c", "a-c", false),
            ("a", "ab", false),
        ] {
            assert_eq!(matches(rule, text), expected, "{rule} {text}");
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Resolvers for the environment, files and arguments of the program.

use std::{env, fmt, fs, path::PathBuf};

use bigip_model::secret::SecretLookup;
use zeroize::Zeroizing;

use crate::{ResolverError, SecretResolver, SecretValue};

type Found = Result<Option<SecretValue>, ResolverError>;

/// These places have one value for each name. To ignore the version of a token
/// would write a different value without a message.
fn without_version(lookup: &SecretLookup) -> Result<(), ResolverError> {
    match lookup.version {
        Some(_) => Err("this resolver has no versions".into()),
        None => Ok(()),
    }
}

/// Returns the name of an environment variable for a secret: capital letters,
/// and `_` in place of each character that is not a letter or a digit.
fn variable(prefix: &str, location: &str) -> String {
    let name = location.chars().map(|character| {
        if character.is_ascii_alphanumeric() {
            character.to_ascii_uppercase()
        } else {
            '_'
        }
    });
    prefix.chars().chain(name).collect()
}

/// Gets secrets from the environment variables of the program.
///
/// The secret `checkout-probe` is in `CHECKOUT_PROBE`, and `kv/shop/api#key` is
/// in `KV_SHOP_API_KEY`.
#[derive(Clone, Debug, Default)]
pub struct EnvSecretResolver {
    prefix: String,
}

impl EnvSecretResolver {
    /// Uses the names without a prefix.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts the prefix in front of each name, such as `BIGIP_`.
    ///
    /// Use one if a person that you do not trust can write the tokens. They
    /// cannot then read the other variables.
    #[must_use]
    pub fn with_prefix(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
        }
    }
}

impl SecretResolver for EnvSecretResolver {
    fn resolve(&self, lookup: &SecretLookup) -> Found {
        without_version(lookup)?;
        match env::var(variable(&self.prefix, &lookup.location)) {
            Ok(value) => Ok(Some(value.into())),
            Err(env::VarError::NotPresent) => Ok(None),
            Err(env::VarError::NotUnicode(_)) => Err("the variable is not text".into()),
        }
    }
}

/// Gets secrets from a `.env` file. The names are the same as for
/// [`EnvSecretResolver`].
///
/// The resolver reads the file for each secret, so a change of the file has an
/// immediate effect. Make sure that only your account can read it.
///
/// A line is `NAME=value`, also after `export`. A `#` starts a comment at the
/// start of a line or after a space. Text in `'` is used as it is. Text in `"`
/// can have `\n`, `\r`, `\t`, `\"`, `\\` and `\$`. A `$` has no special meaning,
/// and a value is always on one line. The last line with a name wins.
#[derive(Clone, Debug)]
pub struct DotEnvSecretResolver {
    path: PathBuf,
    prefix: String,
}

impl DotEnvSecretResolver {
    /// Uses this file, such as `.env`.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            prefix: String::new(),
        }
    }

    /// Puts the prefix in front of each name, as for
    /// [`EnvSecretResolver::with_prefix`].
    #[must_use]
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }
}

impl SecretResolver for DotEnvSecretResolver {
    fn resolve(&self, lookup: &SecretLookup) -> Found {
        without_version(lookup)?;
        let name = variable(&self.prefix, &lookup.location);
        find(&self.path, &name, |line| {
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (name, value) = line.split_once('=')?;
            Some((name.trim_end(), dotenv_value(value.trim())?))
        })
    }
}

/// Returns the value of one `.env` line without its quotes and its comment.
fn dotenv_value(text: &str) -> Option<String> {
    let is_comment =
        |rest: &str| rest.trim_start().is_empty() || rest.trim_start().starts_with('#');
    if let Some(text) = text.strip_prefix('\'') {
        let (value, rest) = text.split_once('\'')?;
        return is_comment(rest).then(|| value.into());
    }
    let Some(text) = text.strip_prefix('"') else {
        let end = text
            .match_indices('#')
            .map(|(at, _)| at)
            .find(|at| text[..*at].is_empty() || text[..*at].ends_with(char::is_whitespace))
            .unwrap_or(text.len());
        return Some(text[..end].trim_end().into());
    };
    let mut value = String::with_capacity(text.len());
    let mut characters = text.chars();
    loop {
        match characters.next()? {
            '"' => return is_comment(characters.as_str()).then_some(value),
            '\\' => match characters.next()? {
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                't' => value.push('\t'),
                character @ ('"' | '\\' | '$') => value.push(character),
                character => value.extend(['\\', character]),
            },
            character => value.push(character),
        }
    }
}

/// Gets secrets from a file with one `name=value` on each line.
///
/// The name is the exact text of the token, such as `checkout-probe` or
/// `kv/shop/api#key`. The value is all the text after the first `=`, without the
/// spaces at its start and end. Quotes have no special meaning. An empty line
/// and a line that starts with `#` have no effect. The last line with a name
/// wins.
///
/// The resolver reads the file for each secret, so a change of the file has an
/// immediate effect. Make sure that only your account can read it.
#[derive(Clone, Debug)]
pub struct KeyValueSecretResolver {
    path: PathBuf,
}

impl KeyValueSecretResolver {
    /// Uses this file.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl SecretResolver for KeyValueSecretResolver {
    fn resolve(&self, lookup: &SecretLookup) -> Found {
        without_version(lookup)?;
        find(&self.path, &lookup.location, |line| {
            let (name, value) = line.split_once('=')?;
            Some((name.trim_end(), value.trim().into()))
        })
    }
}

/// Returns the last value for a name. Each line must be correct, so that a
/// mistake in the file does not become "not found".
fn find(
    path: &PathBuf,
    wanted: &str,
    read: impl for<'a> Fn(&'a str) -> Option<(&'a str, String)>,
) -> Found {
    let text = Zeroizing::new(fs::read_to_string(path)?);
    let mut found = None;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = read(line).filter(|(name, _)| !name.is_empty()) else {
            return Err(format!("line {} is not a name, = and a value", index + 1).into());
        };
        let value = SecretValue::from(value);
        if name == wanted {
            found = Some(value);
        }
    }
    Ok(found)
}

/// An argument after `--secret` has no name or no `=`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("an argument after --secret must have the form NAME=VALUE")]
pub struct ArgumentError;

/// Gets secrets from the arguments of the program.
///
/// The argument is `--secret NAME=VALUE` or `--secret=NAME=VALUE`. The name is
/// the exact text of the token. The last argument with a name wins, and `--`
/// ends the arguments that this reads.
///
/// Other users of the computer can see the arguments of a program, and a shell
/// can keep them in its history. Use this for a test, and a file or a store for
/// other work.
#[derive(Debug)]
pub struct ArgumentSecretResolver {
    secrets: Vec<(String, Zeroizing<String>)>,
}

impl ArgumentSecretResolver {
    /// Reads the arguments of this program.
    ///
    /// # Errors
    /// Returns an error if an argument after `--secret` is not correct.
    pub fn from_program() -> Result<Self, ArgumentError> {
        Self::new(
            env::args_os()
                .skip(1)
                .map_while(|argument| argument.into_string().ok()),
        )
    }

    /// Reads these arguments. Do not include the name of the program.
    ///
    /// # Errors
    /// Returns an error if an argument after `--secret` is not correct.
    pub fn new(
        arguments: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, ArgumentError> {
        let mut secrets = Vec::new();
        let mut arguments = arguments.into_iter().map(Into::into);
        while let Some(argument) = arguments.next() {
            let pair = match argument.as_str() {
                "--" => break,
                "--secret" => arguments.next().ok_or(ArgumentError)?,
                other => match other.strip_prefix("--secret=") {
                    Some(pair) => pair.into(),
                    None => continue,
                },
            };
            match pair.split_once('=') {
                Some((name, value)) if !name.is_empty() => {
                    secrets.push((name.into(), Zeroizing::new(value.into())));
                }
                _ => return Err(ArgumentError),
            }
        }
        Ok(Self { secrets })
    }
}

impl SecretResolver for ArgumentSecretResolver {
    fn resolve(&self, lookup: &SecretLookup) -> Found {
        without_version(lookup)?;
        let found = self
            .secrets
            .iter()
            .rfind(|(name, _)| *name == lookup.location);
        Ok(found.map(|(_, value)| value.to_string().into()))
    }
}

/// Asks other resolvers in order, and returns the first value.
///
/// ```
/// use bigip_secrets::{ArgumentSecretResolver, ChainSecretResolver, DotEnvSecretResolver, EnvSecretResolver};
///
/// let secrets = ChainSecretResolver::new()
///     .then(ArgumentSecretResolver::from_program()?)
///     .then(EnvSecretResolver::new())
///     .then(DotEnvSecretResolver::new(".env"));
/// # Ok::<(), bigip_secrets::ArgumentError>(())
/// ```
///
/// It asks the next resolver only if one does not have the secret. A resolver
/// that fails stops the search, because the next one can have an old value.
#[derive(Default)]
pub struct ChainSecretResolver {
    resolvers: Vec<Box<dyn SecretResolver>>,
}

impl ChainSecretResolver {
    /// Makes a chain that has no resolvers yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a resolver at the end.
    #[must_use]
    pub fn then(mut self, resolver: impl SecretResolver + 'static) -> Self {
        self.resolvers.push(Box::new(resolver));
        self
    }
}

impl fmt::Debug for ChainSecretResolver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChainSecretResolver")
            .field("resolvers", &self.resolvers.len())
            .finish()
    }
}

impl SecretResolver for ChainSecretResolver {
    fn resolve(&self, lookup: &SecretLookup) -> Found {
        for resolver in &self.resolvers {
            if let Some(value) = resolver.resolve(lookup)? {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }
}

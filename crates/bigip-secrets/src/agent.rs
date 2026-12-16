// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::BTreeMap, fmt, sync::Arc};

use bigip_model::secret::{SecretLookup, SecretMap, SecretToken};

use crate::{ResolverError, SecretError, SecretResolver, SecretValue, checked};

/// A secret map, with a resolver for each kind of source.
///
/// Use it in an agent that serves the plans of more than one application. The
/// map gives a name to each secret, and says which application can use it. Then
/// give the driver the resolver for one application:
///
/// ```
/// use bigip_model::secret::SecretToken;
/// use bigip_secrets::{KeyValueSecretResolver, SecretAgent, resolve};
/// # let directory = std::env::temp_dir().join(format!("bigip-secrets-doc-{}", std::process::id()));
/// # std::fs::create_dir_all(&directory)?;
/// # let file = directory.join("secrets");
/// # std::fs::write(&file, "probe/password=example\n")?;
///
/// let map = r#"
///     [sources.local]
///     kind = "file"
///     allow = [{ application = "shop", locations = ["probe/*"] }]
///
///     [secrets.checkout-probe]
///     source = "local"
///     secret = "probe/password"
/// "#.parse()?;
/// let agent = SecretAgent::new(map).with_resolver("file", KeyValueSecretResolver::new(&file));
///
/// let token = SecretToken::new("checkout-probe")?;
/// agent.check("shop", &token)?; // before the first write
/// let shop = agent.for_application("shop"); // for the driver
/// assert_eq!(resolve(&shop, &token)?.reveal(), b"example");
/// assert_eq!(agent.check("bank", &token).unwrap_err().reason(), "not_allowed");
/// # std::fs::remove_dir_all(directory)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct SecretAgent {
    map: Arc<SecretMap>,
    resolvers: BTreeMap<String, Arc<dyn SecretResolver>>,
}

impl SecretAgent {
    /// Makes an agent that has no resolvers yet.
    #[must_use]
    pub fn new(map: SecretMap) -> Self {
        Self {
            map: Arc::new(map),
            resolvers: BTreeMap::new(),
        }
    }

    /// Adds the resolver for a kind of source, such as `vault`. It replaces an
    /// earlier resolver for the same kind.
    ///
    /// Its [`SecretLookup`] has the settings of the source in the map.
    #[must_use]
    pub fn with_resolver(
        mut self,
        kind: impl Into<String>,
        resolver: impl SecretResolver + 'static,
    ) -> Self {
        self.resolvers.insert(kind.into(), Arc::new(resolver));
        self
    }

    /// Returns the secret map.
    #[must_use]
    pub fn map(&self) -> &SecretMap {
        &self.map
    }

    /// Returns the resolver for the driver that writes for one application.
    ///
    /// It returns `None` if the source does not have the secret, so a chain can
    /// ask another resolver. A refusal of the map stops the chain.
    #[must_use]
    pub fn for_application(&self, application: &str) -> impl SecretResolver + Clone + use<> {
        let (agent, application) = (self.clone(), application.to_owned());
        move |lookup: &SecretLookup| -> Result<Option<SecretValue>, ResolverError> {
            match agent.get(&application, &token(lookup)?) {
                Err(SecretError::NotFound(_)) => Ok(None),
                found => Ok(Some(found?)),
            }
        }
    }

    /// Makes sure that the agent can supply a secret to an application now.
    ///
    /// This gets the value and discards it, because only a read shows that the
    /// source gives the secret.
    ///
    /// # Errors
    /// Returns the same errors as [`SecretAgent::get`].
    pub fn check(&self, application: &str, token: &SecretToken) -> Result<(), SecretError> {
        self.get(application, token).map(drop)
    }

    /// Gets the value of a secret from its source.
    ///
    /// A driver that has a resolver from [`SecretAgent::for_application`] calls
    /// this itself.
    ///
    /// # Errors
    /// Returns an error if the map does not permit the lookup, there is no
    /// resolver for the source, or the resolver does not give a value that is
    /// permitted.
    pub fn get(&self, application: &str, token: &SecretToken) -> Result<SecretValue, SecretError> {
        let lookup = self.map.lookup(application, token)?;
        let resolver = self
            .resolvers
            .get(&lookup.kind)
            .ok_or_else(|| SecretError::NoResolver {
                kind: Some(lookup.kind.clone()),
                token: token.clone(),
            })?;
        checked(resolver.resolve(&lookup), token)
    }
}

/// Returns the token that the driver had.
fn token(lookup: &SecretLookup) -> Result<SecretToken, ResolverError> {
    let token = match lookup.source.as_str() {
        "" => SecretToken::new(&*lookup.location)?,
        source => SecretToken::at(source, &*lookup.location)?,
    };
    Ok(match &lookup.version {
        Some(version) => token.with_version(version)?,
        None => token,
    })
}

impl fmt::Debug for SecretAgent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SecretAgent")
            .field("map", &self.map)
            .field("resolvers", &self.resolvers.keys())
            .finish()
    }
}

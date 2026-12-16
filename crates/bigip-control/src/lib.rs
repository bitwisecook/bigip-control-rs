// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read BIG-IP configuration and plan changes to it.
//!
//! This is the one package to import. Each module comes from a smaller package
//! that you can also use alone:
//!
//! | Modules | Package |
//! |---|---|
//! | [`object`], [`ltm`], [`order`], [`lifecycle`], [`observe`] | `bigip-model` |
//! | `api`, `appliance`, [`archive`], `backup`, [`declared`], `load`, [`managed`], `objects`, [`routes`], `ssh`, [`tls`], `transport` | `bigip-device` |
//! | [`profile`] | `bigip-profiler` |
//! | [`application`], [`estate`] | `bigip-orchestrator`, which exports `bigip-estate` again |
//! | `journal` | `bigip-journal` |
//! | [`secret`] | `bigip-model` for the tokens, `bigip-secrets` for the values and `bigip-device` for the writes |
//!
//! [`Report`] gives an error and all its causes as one line.
//!
//! A browser build contains only the modules that are links in this table. The
//! `ssh` module is present only with the `ssh` feature, and `journal` only on
//! Unix.

#[cfg(not(target_family = "wasm"))]
pub use bigip_device::http;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
#[doc(inline)]
pub use bigip_device::ssh;
#[cfg(not(target_family = "wasm"))]
#[doc(inline)]
pub use bigip_device::{api, appliance, backup, load, objects, transport};
#[doc(inline)]
pub use bigip_device::{archive, declared, managed, routes, tls};
#[cfg(unix)]
#[doc(inline)]
pub use bigip_journal as journal;
#[doc(inline)]
pub use bigip_model::{Report, lifecycle, ltm, object, observe, order};
#[doc(inline)]
pub use bigip_orchestrator::{application, estate};
#[doc(inline)]
pub use bigip_profiler as profile;

/// Tokens for secrets, and the resolvers that give a driver the values.
///
/// A plan, an estate or an adaptor has only a [`SecretToken`](secret::SecretToken).
/// The driver has a `SecretResolver`, and gets the value immediately before it
/// sends the change.
///
/// A browser build has the tokens and the secret map, but no values.
pub mod secret {
    #[cfg(not(target_family = "wasm"))]
    #[doc(inline)]
    pub use bigip_device::secrets::{SecretField, SecretFieldError, SecretState, SecretWriteError};
    #[doc(inline)]
    pub use bigip_model::secret::{
        FormatError, MapError, Problem, Refusal, SecretLookup, SecretMap, SecretToken, Secrets,
        TokenError, find, is_secret_field, tokens,
    };
    #[cfg(not(target_family = "wasm"))]
    #[doc(inline)]
    pub use bigip_secrets::{
        ArgumentError, ArgumentSecretResolver, ChainSecretResolver, DotEnvSecretResolver,
        EnvSecretResolver, KeyValueSecretResolver, ResolverError, SecretAgent, SecretError,
        SecretResolver, SecretValue, resolve,
    };
}

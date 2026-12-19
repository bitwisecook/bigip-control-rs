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
//! [`model`] has a generated read type and edit type for each kind of the
//! catalogue, with a cargo feature for each module, such as `model-ltm`.
//!
//! **The new front door.** [`Adaptor::open`], then [`Adaptor::device`], then
//! [`Device::transaction`]. The async form is at the root, and the sync form is
//! [`blocking`], with the same names. [`Error`] is the one taxonomy, and
//! [`Error::retryable`] is the one retry question.
//!
//! A browser build contains only the modules that are links in this table. The
//! `ssh` module is present only with the `ssh` feature, and `journal` only on
//! Unix.

mod adaptor;
pub mod blocking;
mod connection;
pub mod model;
mod pool;
pub mod record;

pub use bigip_adaptor::{ObservationSource, Preview, Read, UnitPreview, View};
pub use bigip_call::clock;
/// The password of an account at each login: the function of the program, and
/// the slot of each connection that holds it.
pub mod credential {
    #[doc(inline)]
    pub use bigip_call::credential::{CredentialProvider, CredentialSlot, Password};
}
pub use adaptor::{Adaptor, Device, Prepared, Run, Transaction};
pub use bigip_call::{Advice, Call, Class, Delivery, Error, InDoubt, Problem, Result, RunRef};
pub use bigip_execution::AuditPolicy;
pub use bigip_object::{
    FieldState, Kind, ObjectRef, Observation, Origin, Presence, Provenance, SourceDifference,
    UnreadReason, Value,
};
pub use bigip_planner::{Activation, Change, Desired, Edit, FieldPath, Proposed, Requirement};
pub use blocking::Adoption;

/// The key of a pool, such as `/Payments/checkout`.
#[must_use]
pub fn pool(path: &str) -> ObjectRef {
    bigip_adaptor::codec::rest::pool(path)
}

/// The transports: the interface of each one, and a module for each
/// implementation. The HTTPS client of the older REST layer is here until that
/// layer moves to the REST driver.
pub mod transport {
    pub use crate::connection::Connection;
    #[cfg(not(target_family = "wasm"))]
    #[doc(inline)]
    pub use bigip_device::transport::*;
    #[doc(inline)]
    pub use bigip_transport::*;

    /// A local file, or bytes in memory.
    pub mod file {
        #[doc(inline)]
        pub use bigip_transport_file::*;
    }

    /// The HTTPS exchange to one management origin.
    #[cfg(not(target_family = "wasm"))]
    pub mod https {
        #[doc(inline)]
        pub use bigip_transport_https::*;
    }

    /// SSH exec, the tmsh login shell and SFTP.
    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    pub mod ssh {
        #[doc(inline)]
        pub use bigip_transport_ssh::*;
    }

    /// The device shell through the iControl REST driver.
    #[cfg(not(target_family = "wasm"))]
    pub mod shell_over_rest {
        #[doc(inline)]
        pub use bigip_transport_shell_over_rest::*;
    }

    /// The `/mgmt/tm/asm` routes of the WAF service through any device
    /// shell: a carrier that a tmsh driver takes for these routes only.
    #[cfg(not(target_family = "wasm"))]
    pub mod asm_shell {
        #[doc(inline)]
        pub use bigip_transport_asm_shell::*;
    }
}

/// The drivers: the native API of each management interface, over a
/// [`Connection`](transport::Connection). A driver is also the raw layer: a
/// program can use it without an adaptor. [`blocking::Adaptor::open`] takes
/// the REST, tmsh and archive drivers.
pub mod driver {
    /// iControl REST: requests, sessions, and sessions that processes share
    /// through a broker.
    pub mod rest {
        #[doc(inline)]
        pub use bigip_driver_rest::*;
    }

    /// tmsh: `list`, transactions and merges, over a tmsh carrier.
    pub mod tmsh {
        #[doc(inline)]
        pub use bigip_driver_tmsh::*;
    }

    /// tmctl: the statistics tables, over a device shell.
    pub mod tmctl {
        #[doc(inline)]
        pub use bigip_driver_tmctl::*;
    }

    /// tmstat: the statistics segments, as files.
    pub mod tmstat {
        #[doc(inline)]
        pub use bigip_driver_tmstat::*;
    }

    /// The Configuration utility: its login form, pages and forms, for the
    /// items that only the GUI writes.
    pub mod tmui {
        #[doc(inline)]
        pub use bigip_driver_tmui::*;
    }

    /// Archives: a UCS, an encrypted UCS, a `QKView` or an SCF, over a source
    /// of bytes.
    pub mod archive {
        #[doc(inline)]
        pub use bigip_driver_archive::*;
    }
}

/// The TLS findings, which read a view.
#[doc(inline)]
/// Files and artefacts: `FileTransfer` over the native file calls of REST,
/// SFTP and the device shell, source URLs, and UCS, SCF, qkview and capture.
pub use bigip_adaptor::files;
pub use bigip_adaptor::tls;
#[cfg(not(target_family = "wasm"))]
pub use bigip_device::http;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
#[doc(inline)]
pub use bigip_device::ssh;
#[cfg(not(target_family = "wasm"))]
#[doc(inline)]
pub use bigip_device::{api, appliance, backup};
#[doc(inline)]
pub use bigip_device::{archive, declared, managed, routes};
/// The encrypted local journal, and the coordinator session that uses it.
#[cfg(unix)]
pub mod journal {
    /// The store interface of execution: a host gives its own store, such as
    /// the private state of a Terraform resource, through
    /// [`Providers::store`](crate::blocking::Providers::store).
    #[doc(inline)]
    pub use bigip_execution::{
        AttemptRecord, Claim, FileStore, Gate, MemoryStore, PARALLEL, RunRecord, RunState, Store,
    };
    #[doc(inline)]
    pub use bigip_journal::*;
    #[doc(inline)]
    pub use bigip_orchestrator::estate::DurableJournal;
}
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
    #[doc(inline)]
    pub use bigip_call::secret::{
        FormatError, MapError, Problem, Refusal, SecretLookup, SecretMap, SecretToken, Secrets,
        TokenError, find, is_secret_field, problem, tokens,
    };
    #[cfg(not(target_family = "wasm"))]
    #[doc(inline)]
    pub use bigip_device::secrets::{SecretField, SecretFieldError, SecretState, SecretWriteError};
    #[cfg(not(target_family = "wasm"))]
    #[doc(inline)]
    pub use bigip_secrets::{
        ArgumentError, ArgumentSecretResolver, ChainSecretResolver, DotEnvSecretResolver,
        EnvSecretResolver, KeyValueSecretResolver, ResolverError, SecretAgent, SecretError,
        SecretResolver, SecretValue, SuppliedSecrets, resolve,
    };
}

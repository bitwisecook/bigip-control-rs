// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read BIG-IP configuration and plan changes to it.
//!
//! This is the one package to import. Each module comes from a smaller package
//! that you can also use alone:
//!
//! | Modules | Package |
//! |---|---|
//! | [`order`], [`estate::lifecycle`] | `bigip-planner` |
//! | [`application::declared`] | `bigip-application` for documents and `bigip-adaptor` for the workload codec |
//! | [`files`], [`logs`], [`stats`], [`tls`] | `bigip-adaptor` |
//! | [`transport`] | `bigip-transport`, implementation packages and the compatibility REST client |
//! | [`profile`] | `bigip-profiler` |
//! | [`application`], [`estate`] | `bigip-orchestrator`, which exports `bigip-estate` again |
//! | `journal` | `bigip-journal` |
//! | [`secret`] | `bigip-call` for tokens, `bigip-secrets` for values |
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
//! The browser build omits native connection implementations and the offline
//! Declarative API rehearsal. The `ssh` module requires the `ssh` feature, and
//! `journal` is available on Unix.

mod adaptor;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
mod bash;
pub mod blocking;
mod connection;
mod estate_allocation;
#[cfg(feature = "document-types")]
mod estate_as3;
mod estate_native;
mod estate_preview;
#[cfg(not(target_family = "wasm"))]
mod estate_providers;
#[cfg(unix)]
mod local_range;
pub mod model;
mod pool;
pub mod record;
mod workload_content;
mod workload_placement;

/// The roles of an account, and what they let it see and change.
pub mod access {
    #[doc(inline)]
    pub use bigip_adaptor::access::{Access, AccountRef, LoginShell, Partition};
}
pub use bigip_adaptor::{ObservationSource, Preview, Read, UnitPreview, View};
pub use bigip_adaptor::{inventory, logs};

/// Device baseline observations and desired provisioning levels.
pub mod baseline {
    pub use bigip_adaptor::baseline::{LicenseStatus, Readiness};
    /// Installed iControl LX and iApps LX packages on the device.
    pub mod extensions {
        pub use bigip_planner::baseline::extensions::{Action, Package, PackageId, Upgrade};
    }
    /// Declarative Onboarding evidence for the device baseline.
    pub mod onboarding {
        pub use bigip_adaptor::baseline::onboarding::{
            Entry, Extension, Footprint, History, InspectionFailure, Preview, SideEffect, Task,
            TaskId, TaskState,
        };
        pub use bigip_adaptor::document_view::{
            DocumentChanges, DocumentObject, DocumentProperty, DocumentView, Effect, FieldChange,
            Unclear, document_view,
        };
        /// A declaration from typed objects or from JSON, with its links.
        pub mod declaration {
            pub use bigip_application::document::{Finding, Level, Link, Rule, Target};
            pub use bigip_application::onboarding::*;
        }
    }
    pub use bigip_adaptor::baseline::{file_objects, first_contact, ha, license, services};
    pub use bigip_planner::baseline::ProvisionLevel;
    pub use bigip_planner::baseline::{
        counters, device_groups, failover, network, network_objects, traffic_groups, trust,
    };
    pub use bigip_planner::baseline::{software, software_boot};
}
pub use bigip_call::clock;
pub use bigip_driver_rest::logout;
/// Allocations from an allocator outside the journal, such as an IPAM.
pub mod allocation {
    pub use crate::estate_allocation::{
        EstateCompensation, EstateCompensationProvider, EstateCompensationReceipt,
        compensate_estate_slot, ensure_estate_slot, inspect_estate_compensation,
        inspect_estate_slot,
    };
    #[cfg(unix)]
    pub use crate::local_range::{LocalRange, LocalRangeConfig};
    #[doc(inline)]
    pub use bigip_execution::allocation::*;
}
/// The password of an account at each login: the function of the program, and
/// the slot of each connection that holds it.
pub mod credential {
    #[doc(inline)]
    pub use bigip_call::credential::{CredentialProvider, CredentialSlot, Password};
}
pub use adaptor::{
    Adaptor, Allocations, Device, Estate, EstateTransaction, Prepared, PreparedEstate, Run,
    Transaction,
};
pub use bigip_call::{
    Advice, Call, Class, Delivery, DeviceIdentity, Error, InDoubt, Problem, Report, Result,
    RetryClass, RunRef,
};
pub use bigip_execution::AuditPolicy;
pub use bigip_object::{
    FieldState, Kind, ObjectId, ObjectRef, Observation, Origin, Presence, Provenance,
    SourceDifference, UnreadReason, Value, ValueRange, VariableValue,
};
pub use bigip_planner::{
    Activation, Change, Desired, Edit, FieldPath, Operation, Proposed, Requirement,
};
pub use blocking::{
    Adoption, Closure, Cohort, EstateGuarantee, EstateState, EstateStatus, Phase, ReleasePolicy,
    Rule, ServingPath, Stage, TrafficPlan,
};

/// The key of a pool, such as `/Payments/checkout`.
#[must_use]
pub fn pool(path: &str) -> ObjectRef {
    bigip_adaptor::codec::rest::pool(path)
}

/// The transports: the interface of each one, and a module for each
/// implementation.
pub mod transport {
    #[doc(hidden)]
    pub use crate::connection::Carries;
    pub use crate::connection::Connection;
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

    /// Application-side HTTP probes on the caller's native network.
    #[cfg(all(not(target_family = "wasm"), feature = "http-probe"))]
    pub use bigip_transport_https::probe;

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

    /// Typed operations for an explicitly selected Bash SSH login.
    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    pub mod bash {
        pub use crate::bash::{BashCapabilities, BashDriver};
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
/// Observations projected from native BIG-IP values.
#[doc(inline)]
pub use bigip_adaptor::projection;
/// Reads of the managed fields of one object, each with a revision.
///
/// `ManagedReads` reads over REST, `managed_read` over tmsh, and
/// `ManagedArchive` from an archive. Each gives a [`projection::Projected`].
/// The projection has a few fields of rules, virtual servers, pools,
/// monitors and DNS pools and names. For all fields of a kind, use
/// [`Device::load`].
///
/// ```
/// use bigip_control::managed::managed_read;
/// use bigip_control::projection::Projected;
/// use bigip_control::transport::{TmshReadCarrier, TmshReply};
/// use bigip_control::{Call, ObjectId, Problem};
///
/// struct Recorded;
///
/// impl TmshReadCarrier for Recorded {
///     fn read_tmsh(&self, _: &Call, _: &str, _: &str) -> Result<TmshReply, Problem> {
///         Ok(TmshReply {
///             stdout: "ltm monitor http /Common/probe {\n    interval 5\n}\n".into(),
///             stderr: String::new(),
///             exit: Some(0),
///         })
///     }
/// }
///
/// let probe = ObjectId::new("east-a", "ltm/monitor/http", "/Common/probe");
/// let fields = serde_json::json!({"interval": null});
/// let read = managed_read(&Call::new(), &Recorded, &probe, &fields)?;
/// let Projected::Present { value, .. } = read else {
///     panic!("the monitor is there");
/// };
/// assert_eq!(value["interval"], 5);
/// # Ok::<(), Problem>(())
/// ```
pub mod managed {
    pub use bigip_adaptor::codec::archive::{ArchiveCodec, ManagedArchive};
    pub use bigip_adaptor::codec::rest::{
        InventoryPages, InventoryRequest, ManagedReads, ProjectedInventory,
    };
    pub use bigip_adaptor::codec::tmsh::managed_read;
}
/// Statistics facets, typed samples and catalogue identities.
pub use bigip_adaptor::stats;
/// The state that a device reports for each object of a workload.
pub use bigip_adaptor::status;
pub use bigip_adaptor::{field, variable};

/// TLS configuration evidence and serving verification.
pub mod tls {
    #[doc(inline)]
    pub use bigip_adaptor::tls::*;
    /// Native collection of a handshake proof for a reviewed serving path.
    #[cfg(not(target_family = "wasm"))]
    pub mod serving;
}
#[cfg(not(target_family = "wasm"))]
pub use http;
/// The encrypted local journal, and the coordinator session that uses it.
#[cfg(unix)]
pub mod journal {
    /// The store interface of execution: a host gives its own store, such as
    /// the private state of a Terraform resource, through
    /// [`Providers::store`](crate::blocking::Providers::store).
    #[doc(inline)]
    pub use bigip_execution::{
        AttemptRecord, Claim, FileStore, Gate, LastWriter, MemoryStore, PARALLEL, RunRecord,
        RunState, Store, Unproven,
    };
    #[doc(inline)]
    pub use bigip_journal::*;
    #[doc(inline)]
    pub use bigip_orchestrator::estate::DurableJournal;
}
pub use bigip_planner::order::{self, DraftPreview};
/// Workload documents and release planning.
pub mod application {
    pub use crate::estate_preview::{EstatePreview, EstatePreviewError};
    pub use bigip_application::association;
    /// Native workload documents and their checked device placement.
    pub mod native {
        pub use crate::estate_native::{
            CONFIG_SYNC_CONVERGENCE, ConfigSyncExecutor, DirectHttpsBindings,
            DirectHttpsStageAction, DirectHttpsStageSource, NativeEvidence, NativeExecutor,
            NativeReceipt, NativeStage, NativeStageInput, PartitionSaveExecutor,
            PartitionSaveReader, PartitionSaveSelection, PartitionSnapshot, ReviewedConfigSync,
            ReviewedNativeStage, ReviewedPartitionSave, SAVED_PARTITION, STAGED_REVISION,
            StagedNativeRevision, direct_https_document, direct_https_stages,
        };
        pub use crate::workload_content::Artefacts;
        pub use crate::workload_placement::{
            PlacementAuthorities, compile_for_placement, names_for_placement,
        };
        pub use bigip_application::native::{
            Bridge, Document, NameBinding, NameFacts, NameMatch, NameRequest, NameSource, Names,
            NamingPolicy, Origin, Pack, Packs, Placement, ProposedName, Resource, Workload,
            authority_order,
        };

        /// Compiles a native workload for one device using the built-in catalogue.
        ///
        /// # Errors
        /// As [`Document::compile`].
        pub fn compile(
            document: &Document,
            authority: &str,
            placement: &Placement,
        ) -> Result<Workload, crate::Problem> {
            document.compile(bigip_adaptor::schema(), authority, placement)
        }

        /// Compiles a native workload into per-authority device plans.
        ///
        /// # Errors
        /// The document has invalid placement, native keys, fields or dependencies.
        pub fn compile_estate(
            document: &Document,
            placement: &Placement,
        ) -> Result<std::collections::BTreeMap<String, Workload>, crate::Problem> {
            document.compile_estate(bigip_adaptor::schema(), placement)
        }
    }
    /// Declarative API workload documents and their offline rehearsal.
    pub mod declared {
        pub use bigip_adaptor::codec::declared::{
            Action, ApplicationRead, Applications, Blocker, Change, Check, Comparison,
            DeclaredView, Doubt, ObservedApplication, ObservedResource, Plan, PlanError,
            ResourceAction, Unconfirmed, document_view,
        };
        #[cfg(not(target_family = "wasm"))]
        pub use bigip_adaptor::codec::declared::{Applied, ApplyError, Fault, Rehearsal};
        pub use bigip_application::declared::*;
    }

    /// AS3 declarations, and what a deployment of one tenant changes.
    #[cfg(feature = "document-types")]
    pub mod as3 {
        pub use crate::estate_as3::{As3Task, verify_estate_task};
        pub use bigip_application::as3::*;
        pub use bigip_planner::as3::files::{FileState, Reason, TemporaryFile};
        pub use bigip_planner::as3::{Effect, ObjectChange, Review};
    }

    /// Templates of FAST. AS3 deploys what FAST renders.
    #[cfg(feature = "document-types")]
    pub use bigip_application::fast;

    pub use crate::blocking::{TrafficControl, TrafficScopes};
    pub use bigip_application::{document, iapps, iapps_lx};
    pub use bigip_orchestrator::application::{
        Error, GateDecision, Ingress, Progress, Release, ReleaseStrategy, ReleaseView, Rollout,
        Scope, Share, Stage, StageIntent, Strategy, TrafficStage,
    };
}
/// Estate definitions, planning, execution and stock providers.
pub mod estate {
    #[doc(inline)]
    pub use bigip_orchestrator::estate::*;

    /// Native transport-backed estate providers.
    #[cfg(not(target_family = "wasm"))]
    pub mod providers {
        pub use crate::estate_providers::{
            AcmeCertificate, AcmeClient, AcmeDirectory, AcmeDnsChallenge, AcmeDnsRoute,
            AcmeObservation, AcmeOrderReceipt, AcmeRequest, AcmeStart, AcmeSubmission,
        };
        pub use crate::estate_providers::{
            CertificateRequestEvidence, CertificateValidationError, CloudMapHttp, CloudMapScope,
            CompleteCrl, ConsulHttp, ConsulScope, DnsHttp, DnsScope, DockerHttp, DockerScope,
            Ec2Http, Ec2Scope, ImportedCertificate, IssuerTrust, KubernetesHttp, KubernetesScope,
            NetBoxHttp, NetBoxScope, OpenBaoKv, OpenBaoLease, OpenBaoLeaseProof, OpenBaoLeaseScope,
            OpenBaoPki, OpenBaoPkiScope, OpenBaoScope, Rfc2136Scope, Rfc2136Tcp, TargetGroupHttp,
            TargetGroupScope, certificate_public_key, validate_complete_crl,
            validate_imported_certificate,
        };
        pub use crate::estate_providers::{NtpEvidence, NtpScope, OpenBaoSigningAudit, read_ntp};
        pub use crate::estate_providers::{
            OpenBaoIssue, OpenBaoIssued, OpenBaoPkiSigner, OpenBaoSignRequest,
        };
    }
}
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
        TokenError, find, is_secret, is_secret_field, problem, tokens,
    };
    #[cfg(not(target_family = "wasm"))]
    #[doc(inline)]
    pub use bigip_secrets::{
        ArgumentError, ArgumentSecretResolver, ChainSecretResolver, DotEnvSecretResolver,
        EnvSecretResolver, KeyValueSecretResolver, ResolverError, SecretAgent, SecretError,
        SecretResolver, SecretValue, SuppliedSecrets, resolve,
    };
}

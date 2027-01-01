// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * The sync entry, for Node.js scripts: the names of the main entry, with sync results. Each call that does I/O waits
 * on the thread of the caller, and takes `{ timeout }` in milliseconds. The limit counts from the start of the call,
 * and the error is a `WaitTimeoutError` with the name `TimeoutError`. Before the admission, the request ends. After
 * it, only the wait ends: the run continues, and `tx.run` gives it.
 *
 * It accepts only sync exchanges, resolvers and credentials functions, and runs them on the thread that waits. An async
 * function needs the event loop, which a sync call holds, so the types refuse it and `Adaptor.open` throws
 * `UnsupportedError`.
 *
 * @example
 * ```ts
 * using adaptor = Adaptor.open({ "east-a": new RestDriver(Connection.https("bigip.example:443", "admin")) },
 *   { credentials: (authority, account) => vault.password(authority, account) });
 * const device = adaptor.device("east-a");
 * using tx = device.transaction({ requestId: "change-1" });
 * tx.set(device.key("ltm/pool", "/Common/web"), ["members", "/Common/web1:80", "ratio"], 5);
 * const outcome = tx.commit({ timeout: 30_000 });
 * ```
 * @module
 */

import "../adaptor/native.mjs";

export { Adaptor } from "./adaptor.mjs";
export type { SyncAdaptorOptions } from "./adaptor.mjs";
export { Device } from "./device.mjs";
export { CachedDriver, ListDriver } from "../driver/composition.mjs";
export type { CacheOptions, DriverTree } from "../driver/composition.mjs";
export type { Baseline, Workloads } from "./device.mjs";
export { Connection, RestDriver, Route, TmshDriver, TmshWriter } from "./drivers.mjs";
export type {
  AdaptorDriver, Drivers, SyncCredentialsFunction, SyncDriverOptions, SyncDriverSettings, SyncExchangeAnswer,
  SyncExchangeLike, SyncResolver,
} from "./drivers.mjs";
export { Run } from "./run.mjs";
export type { Outcome, OutcomeActions } from "./run.mjs";
export { Draft, Prepared, Transaction } from "./transaction.mjs";
export type { EncryptedUCSOptions, EncryptedUCSReceipt, EncryptedUCSRequest, UCSStaging } from "../adaptor/ucs-download.mjs";
export type { SyncOptions } from "../adaptor/run.mjs";
export {
  BigipError, CancelledError, Claim, ConflictError, DeadlineError, DeniedError, ExhaustedError, FastApplication,
  FixtureDevice,
  InDoubtError, IntegrityError, InternalError, InvalidError, InvalidRangeError, Key, LostRaceError, MissingInputError,
  NotFoundError, NotLoadedError, ObservedObject, PartialError, Pending, RefusedError, StaleError,
  UnauthenticatedError, UnavailableError, UnknownBigipError, UnsupportedError, View, WaitTimeoutError, isBigipError,
  certificateExpiryInventory, certificateFindings, isRetryable, sslProfileFindings, verifyTLSRollout,
} from "../adaptor/index.mjs";
export type {
  Activation, AdoptOptions, AnyBigipError, AttemptRecord, BigipErrorFields, BlockedPreview, Change,
  ConvergeOptions, CertificateExpiryInventory, CertificateExpiryState, CertificateFileExpiry,
  CertificateInventoryRefusal, CertificateUnreadReason, CertificateFinding, CertificateFindings,
  SslCipherSetting, SslProfileFinding, UnreadCertificateFile, Credential, Delivery, DeviceRef, Edits,
  ErrorClass, ErrorKind, Field, FieldInput, FieldPath, FieldRecord, FixtureAnswer, InPlaceOwner,
  IrreversibleStep, KeptLoadOptions, KeyRecord, LastAttempt, LoadOptions, LoadScope, NativeDetail,
  ObjectClassification, ObservedObjectRecord, PersistenceCount, PersistenceQuery, PresentCopy, OperationRef, OrderedGroup,
  Preview, PreviewWarning, ReadyPreview, RelinquishOptions, RequestIdentity, RetryAdvice, RunClosure,
  RunDecision, RunRef, RunReview, RunState, RunStatus, Scalar, SourceDifference, SourceValue, StatisticObject,
  StatisticSample, StatisticValue, Statistics, StoredPreview, TransactionOptions, Value, ValueRecord,
  ViewRecord, TLSConfiguredInventory, TLSConfiguredSelection, TLSHandshakeProof, TLSLeafIdentity,
  TLSRequiredSelection, TLSRollout, TLSRolloutVerification, TLSScopeHold, TLSSelectionStatus,
  TLSSelectionVerification, TLSSelector, TLSServingPath, CacheStatus, KeptOptions, TemporaryFile, TenantChange,
  TenantReview,
} from "../adaptor/index.mjs";
export type {
  BaselineDrafts, BootVolume, FirstContact, LicenseStatus, NetworkChange, NetworkService, NetworkSettings,
  NetworkSettingsOf, OnboardingChanges, OnboardingDocument, OnboardingEntry, OnboardingExtension,
  OnboardingFieldChange, OnboardingPreview, OnboardingSideEffect, OnboardingTask, OnboardingValue,
  ProvisionLevel, Readiness, ReadinessFlags, SoftwareImage, SoftwareInventory, SoftwareRelease,
} from "../baseline/index.mjs";
export { SecretToken } from "../secret/index.mjs";
export { inspectTLSHandshakeSync as inspectTLSHandshake, probeTLSHandshakeSync as probeTLSHandshake } from "../transport/tls-handshake.mjs";
export { observeHTTPSync as observeHTTP } from "../transport/http-probe.mjs";
export { httpProbeReceipt } from "../transport/http-probe-receipt.mjs";
export type { HTTPProbeReceipt, HTTPProbeTarget } from "../transport/http-probe-receipt.mjs";
export type {
  HTTPProbeEvidence, HTTPProbeMethod, HTTPProbeProtocol, HTTPProbeRequest, HTTPProbeTrust, HTTPProbeVerifiedTrust,
} from "../transport/http-probe.mjs";
export type {
  SyncTLSConnection as TLSConnection, TLSHandshakeObservation, TLSHandshakeOptions, TLSInspection,
  TLSSNIMode, TLSSocketAddress,
} from "../transport/tls-handshake.mjs";
export { ArchiveDriver, TmctlDriver, TmuiDriver } from "../transport/index.mjs";
export type {
  ArchiveFormat, ArchiveOptions, ConnectedDriver, ConnectionKind, HttpsOptions, NameOption, RestOptions, TmshOptions,
} from "../transport/index.mjs";
export { defineWorkload } from "../workload/index.mjs";
export type {
  As3Declaration, Component, ComponentBridge, ComponentKind, ComponentSpec, ComponentUses, Dimension, DocumentHeader,
  DocumentValue, FastRequest, IappChange, Management, ObjectStatus, Placement,
  WorkloadDocument, WorkloadDrafts,
} from "../workload/index.mjs";

export type { InventorySearchCriterion, InventorySearchQuery, InventorySearchValue } from "../driver/inventory-search.mjs";

export { openLogReader } from "../adaptor/node-logs.mjs";
export { logKinds } from "../adaptor/logs.mjs";
export type { LogBatch, LogEvidence, LogKind, LogOrigin, LogReader } from "../adaptor/logs.mjs";
export type { RrdDataset, RrdHistory, RrdQuery, RrdRow, RrdSample } from "../driver/rrd.mjs";

export type {
  RrdArchive, RrdArchiveConsistency, RrdArchiveOrigin, RrdArchiveReceipt, RrdArchiveRequest,
  SyncRrdArchiveProvider, SyncRrdArchiveStream,
} from "../profile/rrd-archive.mjs";
export { InventoryCursor, InventoryScan, InventorySet, InventorySnapshot } from "../driver/inventory.mjs";
export type { InventoryLink, InventoryLinkReason, InventoryPage, InventoryQuery, InventoryRequest, InventoryScope, RestInventory } from "../driver/inventory.mjs";

export type { TCPConnection, TCPListenerScope, TCPMatch, TCPOwnerScope, TCPSample, TCPTuple } from "../driver/tcp.mjs";

export { observeTLSServingSync as observeTLSServing, tlsServingTrustRevision } from "../adaptor/tls-serving.mjs";
export type { TLSServingAttribution, TLSServingOptions } from "../adaptor/tls-serving.mjs";

export { reviewTCPConnection } from "../driver/tcp-receipt.mjs";
export type { TCPConnectionReceipt, TCPConnectionReview, TCPConnectionScope, TCPConnectionSelection } from "../driver/tcp-receipt.mjs";

export { captureTLSHandshakeSync as captureTLSHandshake } from "../transport/capture-tls-handshake.mjs";
export { reviewTLSHandshake } from "../transport/tls-handshake-receipt.mjs";
export type { TLSHandshakeReceipt, TLSHandshakeReview, TLSHandshakeSelection, TLSHandshakeTarget }
  from "../transport/tls-handshake-receipt.mjs";

export { reviewTLSListener } from "../driver/tls-listener-receipt.mjs";
export type { TLSListenerBinding, TLSListenerReceipt, TLSListenerReview, TLSListenerSelection } from "../driver/tls-listener-receipt.mjs";

export { SyncConnectedEstate as ConnectedEstate } from "../adaptor/association.mjs";
export type {
  AssociationLookup, AssociationObject, AssociationReport, AssociationSource,
  SyncAssociationResolver as AssociationResolver, WorkloadAssociation, WorkloadId,
} from "../adaptor/association.mjs";

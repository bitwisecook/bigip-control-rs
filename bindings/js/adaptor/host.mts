// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// What the native module gives: its functions, and the values as they come from it. The package does not export this
// module.

import type { CacheStatus } from "./cache.mjs";
import type { RawRrdHistory, RawRrdQuery } from "../driver/rrd.mjs";
import type { TLSServingAttribution } from "./tls-serving.mjs";
import type { AssociationInput, RawAssociationReport, SelectorParts } from "./association.mjs";
import type { RawRrdArchive } from "./rrd-archive.mjs";
import type { EncryptedUCSReceipt } from "./ucs-download.mjs";
import type { NativeError } from "./errors.mjs";
import type { RawLogEvidence } from "./logs.mjs";
import type { RunState } from "./run.mjs";
import type { Change, OrderedGroup } from "./preview.mjs";
import type { RawTLSHandshakeProof, RawTLSRolloutVerification, TLSConfiguredInventory, TLSHandshakeProof, TLSRollout, TLSServingPath } from "./tls-rollout.mjs";
import type { CertificateFinding, SslProfileFinding, UnreadCertificateFile } from "./tls-findings-types.mjs";
import type { Field, ObjectClassification, Value } from "./view.mjs";

declare const kind: unique symbol;

/** An object of the library that JavaScript only gives back to the native module. */
export interface Handle<K extends string> { readonly [kind]: K }

export type AdaptorHandle = Handle<"adaptor">;
export type CallHandle = Handle<"call">;
export type DeviceHandle = Handle<"device">;

export type DraftHandle = Handle<"draft">;
export type FastHandle = Handle<"fast">;
export type FixtureHandle = Handle<"fixture">;
export type OutcomeHandle = Handle<"outcome">;
export type PreparedHandle = Handle<"prepared">;
export type RunHandle = Handle<"run">;
export type SlotHandle = Handle<"slot">;
export type ViewHandle = Handle<"view">;
export type LogHandle = Handle<"log">;
export type InventorySetHandle = Handle<"inventory-set">;
export type InventorySnapshotHandle = Handle<"inventory-snapshot">;
export type InventoryScanHandle = Handle<"inventory-scan">;
export type InventoryCursorHandle = Handle<"inventory-cursor">;

export type InventoryCapture = readonly [authority: string, kind: string, partition: string,
  fields: readonly string[], pageSize: number, maxRows: number];
export type InventoryScopeTexts = readonly [kind: string, partition: string];
export interface InventoryInfo {
  readonly authority: string;
  readonly member: string;
  readonly version: string;
  readonly build: string;
  readonly readAtMilliseconds: number;
}
/** Why a captured configuration link did not resolve within the snapshot. */
export type InventoryLinkReason = "not-configured" | "not-found" | "not-loaded";
export type RawInventoryLink = readonly ["resolved", RawObject] | readonly [InventoryLinkReason, null];


/** The answer of the native module: an error, or a value. */
export type Result<T> = readonly [error: NativeError, value: null] | readonly [error: null, value: T];

/** What starts a call with I/O: the result for the sync form, and a Promise of it for the async form. */
export type Started<T> = Result<T> | Promise<Result<T>>;

export interface RawKey {
  readonly kind: string;
  readonly name?: string | null;
  readonly parent?: RawKey | null;
}

export interface RawObject {
  readonly key: RawKey;
  readonly source: string;
  readonly presence: "present" | "absent" | "unknown";
  readonly revision: bigint | null;
  readonly classification?: ObjectClassification;
  readonly fields: readonly Field[];
  readonly parts: readonly (readonly [string, RawObject])[];
  readonly blocks?: readonly (readonly [string, readonly RawObject[]])[];
  readonly sources?: readonly (readonly [string, string])[];
}

export interface RawDifference {
  readonly key: RawKey;
  readonly field: string;
  readonly kept: Field | null;
  readonly keptSource: string;
  readonly source: string;
  readonly other: Field;
}

/** The value of a database variable. `type` is a `bigip_variable_type`. */
export interface RawVariable {
  readonly type: number;
  readonly value: boolean | bigint | string | null;
}

/** The range of a database variable. `type` is a `bigip_variable_range_type`. */
export interface RawVariableRange {
  readonly type: number;
  readonly min: bigint | null;
  readonly max: bigint | null;
  readonly words: readonly string[];
  readonly text: string;
}

export type RawCertificateTimestamp = readonly [seconds: bigint, nanoseconds: number];

export type HTTPProbeInput = [
  endpoint: string, vantage: string, scopeRevision: string, authority: string,
  resource: string, httpHost: string, caPem: string, leafSHA256: Uint8Array | null,
  protocol: number, method: number, trust: number, timeoutMs: number,
];

export interface RawHTTPProbeEvidence {
  readonly vantage: string;
  readonly scopeRevision: string;
  readonly endpoint: string;
  readonly authority: string;
  readonly resource: string;
  readonly httpHost: string | null;
  readonly peer: string;
  readonly local: string | null;
  readonly startedAt: RawCertificateTimestamp;
  readonly headersElapsed: readonly [seconds: bigint, nanoseconds: number];
  readonly requestedProtocol: number;
  readonly observedProtocol: number;
  readonly method: number;
  readonly verified: {
    readonly name: string;
    readonly leafSHA256: Uint8Array;
    readonly rootsSHA256: Uint8Array | null;
  } | null;
  readonly status: number;
  readonly headers: readonly (readonly [string, string])[];
}

export interface RawTLSHandshake {
  readonly endpoint: string;
  readonly verifiedName: string;
  readonly sni: "send" | "omit";
  readonly startedAt: readonly [bigint, number];
  readonly trustRootsSHA256: Uint8Array;
  readonly leafDER: Uint8Array;
}

export interface RawTLSAddress {
  readonly ip: string;
  readonly port: number;
  readonly scopeId: number;
}

export interface RawTLSInspection {
  readonly handshake: RawTLSHandshake;
  readonly local: RawTLSAddress;
  readonly peer: RawTLSAddress;
}

export type TLSInspectionDispatch = (slot: SlotHandle, evidence: RawTLSInspection) => void;

export interface RawCertificateExpiry {
  readonly authority: string;
  readonly readAt: RawCertificateTimestamp | null;
  readonly complete: boolean;
  readonly refusal: { readonly class: string; readonly code: string; readonly message: string } | null;
  readonly files: readonly {
    readonly key: RawKey;
    readonly expires: RawCertificateTimestamp | null;
    readonly state: number;
    readonly reason: number;
    readonly detail: string | null;
  }[];
}

export interface RawView {
  readonly handle?: ViewHandle;
  readonly authority: string;
  readonly observations: readonly RawObject[];
  readonly differences?: readonly RawDifference[] | null;
  /** Milliseconds since 1970 of the oldest answer, if the source tells it. */
  readonly readAt?: number;
}

/** The place of an object in a view: its index, then the index of a part of it, and so on. */
export type ObjectIndex = readonly (number | string)[];

/** One link: the name that it gives, the key of the object, the field, and why it leads to no object. */
export type RawLink = readonly [name: string | null, key: RawKey | null, field: string, error: NativeError | null];

/** Links in the order of the device. `complete` is false if the view can lack some of them. */
export interface RawLinks { readonly complete: boolean; readonly entries: readonly RawLink[] }

export type RawRun = readonly [handle: RunHandle, id: string];
export type RawOutcome = readonly [handle: OutcomeHandle, committed: boolean, attempt: string | null];
export type RawPrepared = readonly [handle: PreparedHandle, run: RawRun, preview: RawPreview];
export type RawDraft = readonly [handle: DraftHandle, requestId: string];

export type RawFastApplication = readonly [
  handle: FastHandle, template: string, tenant: string, name: string, declaration: string,
];

export interface RawStatus {
  readonly id: string;
  readonly state: RunState;
  readonly attempts: number;
  readonly cause: NativeError | null;
  /** The JSON of the closure, or null. */
  readonly closed: string | null;
}

export interface RawPreview {
  readonly json?: string;
  readonly digest: string;
  readonly ready: boolean;
  readonly changes: readonly (Omit<Change, "key"> & { readonly key: RawKey })[];
  readonly blockers: readonly NativeError[];
  readonly groups?: readonly (Omit<OrderedGroup, "keys"> & { readonly keys: readonly RawKey[] })[];
}

export interface RawClaim {
  readonly authority: string;
  readonly key: RawKey;
  readonly owner: string;
  readonly managed: readonly string[];
  readonly revision: bigint | null;
  readonly digest: string;
  readonly actor: string;
  readonly approval: string;
  /** Seconds since 1970. */
  readonly at: bigint | number;
}

/** A value of an edit: a scalar or a list. */
export type RawValue = Value["type"] extends string ? string | number | bigint | boolean | readonly RawValue[] : never;

/** A field of an edit: its name, and its value or the source of a pending value. */
export type RawEdit = readonly [name: string, value: RawValue | null, pending: string | null];

/** The kinds and the names of a key, from the object to the part. */
export type KeyTexts = readonly string[];

/** The secret, the source and the version of a token. */
export type TokenTexts = readonly [secret: string, source: string | null, version: string | null];

/** What the native module calls for an exchange, a resolver or a credentials function of the program. */
export type HostFunction = (...args: never[]) => void;

/** A connection as the native module reads it. */
export type RawConnection = readonly [kind: string, ...parts: unknown[]];

export type RawDriver = RawLeafDriver
  | readonly [kind: "list", rule: "ordered", children: readonly RawDriver[]]
  | readonly [kind: "cached", child: RawDriver, maxAgeMilliseconds: number, maxBytes: number];

export type RawLeafDriver = readonly [
  kind: "rest" | "tmsh" | "tmctl" | "archive", connection: RawConnection, tmui: RawConnection | null, asm: RawConnection | null,
  shell: RawConnection | null, format: string | null, secret: string | null, source: string | null,
  version: string | null, name: string | null,
];

type Io<Args extends readonly unknown[], T> = (sync: boolean, call: CallHandle | null, ...args: Args) => Started<T>;

type DriverSettingsRaw = [resolver: HostFunction | null, credentials: HostFunction | null, request: string];

/** The functions of the native module: `native/exports.c`. */
export interface Native {
  logOpen(source: number, authority: string, member: string, version: string, build: string): Result<LogHandle>;
  logPush(reader: LogHandle, bytes: Uint8Array, receivedAtMs: number): Result<readonly RawLogEvidence[]>;
  logInterrupted(reader: LogHandle, receivedAtMs: number): Result<readonly RawLogEvidence[]>;
  driverRrdHistory: Io<[driver: RawLeafDriver, resolver: HostFunction | null, credentials: HostFunction | null,
    query: RawRrdQuery], RawRrdHistory>;
  deviceRrdArchive: Io<[DeviceHandle, readonly [string, string, string, string, string], number, number,
    HostFunction], RawRrdArchive>;
  slotRrdAnswer(slot: SlotHandle, ...parts: readonly (string | number | Uint8Array)[]): boolean;
  adaptorOpen: Io<[drivers: readonly (readonly [string, RawDriver])[], journal: string | null,
    resolver: HostFunction | null, credentials: HostFunction | null], AdaptorHandle>;
  adaptorDevice(adaptor: AdaptorHandle, authority: string): Result<DeviceHandle>;
  adaptorRun: Io<[AdaptorHandle, id: string], RawRun>;
  adaptorRunForRequest: Io<[AdaptorHandle, requestId: string], RawRun>;
  adaptorRecover: Io<[AdaptorHandle], readonly RawStatus[]>;
  invoke(request: string): Result<string>;
  driverInvoke: Io<[driver: RawLeafDriver, ...DriverSettingsRaw], string>;
  inventorySnapshot: Io<[driver: RawLeafDriver, resolver: HostFunction | null, credentials: HostFunction | null,
    requests: readonly InventoryCapture[]], InventorySnapshotHandle>;
  inventorySet: Io<[driver: RawLeafDriver, resolver: HostFunction | null, credentials: HostFunction | null,
    requests: readonly InventoryCapture[]], InventorySetHandle>;
  inventoryRefresh: Io<[handle: InventorySetHandle, scopes: readonly InventoryScopeTexts[]], void>;
  inventoryCurrent(handle: InventorySetHandle): Result<InventorySnapshotHandle>;
  inventoryProjection(handle: InventorySetHandle, scope: InventoryScopeTexts):
    Result<InventoryInfo & { readonly observations: readonly RawObject[] }>;
  inventoryInfo(handle: InventorySnapshotHandle): InventoryInfo;
  inventoryView(handle: InventorySnapshotHandle): RawView;
  inventoryLink(handle: InventorySnapshotHandle, key: KeyTexts, field: string): Result<RawInventoryLink>;
  inventoryScan(handle: InventorySnapshotHandle, kind: string, partition: string | null,
    fields: readonly string[] | null): Result<InventoryScanHandle>;
  inventorySearch(handle: InventorySnapshotHandle, query: string): Result<InventoryScanHandle>;
  inventoryCoverage(handle: InventoryScanHandle): boolean;
  inventorySharesRevision(first: InventoryScanHandle, second: InventoryScanHandle): boolean;
  inventoryPage(handle: InventoryScanHandle, limit: number, after: InventoryCursorHandle | null):
    Result<readonly [readonly RawObject[], InventoryCursorHandle | null]>;
  driversInvoke: Io<[drivers: readonly (readonly [string, RawLeafDriver])[], ...DriverSettingsRaw], string>;
  adaptorWorkloadAssociations: Io<[AdaptorHandle, by: number, parts: SelectorParts, HostFunction], RawAssociationReport>;
  deviceKey(device: DeviceHandle, key: readonly [kind: string, path: string]): Result<RawKey>;
  deviceLoad: Io<[DeviceHandle, kind: string | null, keys: readonly KeyTexts[], follow: readonly string[],
    whole: boolean, partial: boolean], RawView>;
  deviceLoadKept: Io<[DeviceHandle, kind: string | null, keys: readonly KeyTexts[], follow: readonly string[],
    whole: boolean, maxAgeMilliseconds: number, partial: boolean], RawView>;
  deviceNames: Io<[DeviceHandle, kind: string, maxAgeMilliseconds: number], readonly RawKey[]>;
  deviceCaches(device: DeviceHandle): Result<readonly CacheStatus[]>;
  deviceClearCaches(device: DeviceHandle): Result<unknown>;
  deviceStatistics: Io<[DeviceHandle, ViewHandle, kind: string], string>;
  devicePersistenceCount: Io<[DeviceHandle, query: string], string>;
  deviceDownloadEncryptedUCS: Io<[DeviceHandle, member: string, version: string, build: string,
    name: string, size: number | bigint, sha256: string, maxBytes: number | bigint, staging: HostFunction],
    EncryptedUCSReceipt>;
  deviceTransaction(device: DeviceHandle, requestId: string | null): Result<RawDraft>;
  deviceDraft(device: DeviceHandle, name: string, texts: readonly string[], generation: number | bigint | null,
    tokens: readonly TokenTexts[]): Result<RawDraft>;
  deviceWorkloadStatus: Io<[DeviceHandle, document: string, placement: string], string>;
  deviceFastRender: Io<[DeviceHandle, request: string], RawFastApplication>;
  deviceFastDraft(device: DeviceHandle, application: FastHandle, owner: string, requestId: string): Result<RawDraft>;
  deviceBaseline: Io<[DeviceHandle, name: string, argument: string | TokenTexts | null], string>;
  deviceRestore(device: DeviceHandle, stored: string): Result<RawDraft>;
  deviceAdopt: Io<[DeviceHandle, keys: readonly KeyTexts[], owner: string, managed: readonly string[], actor: string,
    approval: string, expected: ViewHandle | null], readonly RawClaim[]>;
  deviceClaims: Io<[DeviceHandle, keys: readonly KeyTexts[]], readonly (RawClaim | null)[]>;
  devicePresentCopy: Io<[DeviceHandle, keys: readonly KeyTexts[]], readonly [key: RawKey, version: string] | null>;
  deviceRelinquish: Io<[DeviceHandle, keys: readonly KeyTexts[], owner: string, actor: string, approval: string],
    readonly RawClaim[]>;
  txSetOwner(tx: DraftHandle, owner: string): Result<unknown>;
  txSet(tx: DraftHandle, device: DeviceHandle, key: KeyTexts, path: readonly string[], value: RawValue): Result<unknown>;
  txClear(tx: DraftHandle, device: DeviceHandle, key: KeyTexts, path: readonly string[]): Result<unknown>;
  txPending(tx: DraftHandle, device: DeviceHandle, key: KeyTexts, path: readonly string[], source: string): Result<unknown>;
  txAdd(tx: DraftHandle, device: DeviceHandle, key: KeyTexts, fields: readonly RawEdit[]): Result<unknown>;
  txDelete(tx: DraftHandle, device: DeviceHandle, key: KeyTexts): Result<unknown>;
  txFollowCopies(tx: DraftHandle): Result<null>;
  txActivation(tx: DraftHandle, device: DeviceHandle, key: KeyTexts, mode: string): Result<unknown>;
  txConverge(tx: DraftHandle, device: DeviceHandle, key: KeyTexts, fields: readonly RawEdit[],
    managed: readonly string[] | null): Result<unknown>;
  txSecret(tx: DraftHandle, device: DeviceHandle, key: KeyTexts, path: readonly string[], ...token: TokenTexts): Result<unknown>;
  txStored(tx: DraftHandle): Result<string>;
  txPreview(tx: DraftHandle): Result<RawPreview>;
  txCheck(tx: DraftHandle): Result<readonly NativeError[]>;
  txRun(tx: DraftHandle): RawRun | null;
  txLoad: Io<[DraftHandle], unknown>;
  txCompare: Io<[DraftHandle], unknown>;
  txTenantReviews(tx: DraftHandle): Result<string>;
  txQualify: Io<[DraftHandle], RawPreview>;
  txFindRun: Io<[DraftHandle], RawRun | null>;
  txSubmit: Io<[DraftHandle], RawRun>;
  txCommit: Io<[DraftHandle], RawOutcome>;
  txPrepare: Io<[DraftHandle], RawPrepared>;
  txSetHoldLimit(tx: DraftHandle, seconds: number): Result<unknown>;
  txAcceptIrreversible(tx: DraftHandle): Result<unknown>;
  txForbidIrreversible(tx: DraftHandle): Result<unknown>;
  txAcceptOrdered(tx: DraftHandle): Result<unknown>;
  preparedCommit: Io<[PreparedHandle], RawOutcome>;
  preparedStop: Io<[PreparedHandle], RawStatus>;
  runStatus: Io<[RunHandle], RawStatus>;
  runOutcome: Io<[RunHandle], RawOutcome>;
  runStop: Io<[RunHandle], RawStatus>;
  runReview: Io<[RunHandle], string>;
  runTemporaryFiles: Io<[RunHandle], string>;
  runClose: Io<[RunHandle, digest: string, actor: string, reason: string], RawStatus>;
  outcomeRevert: Io<[OutcomeHandle], RawOutcome>;
  outcomeRun(outcome: OutcomeHandle): RawRun;
  outcomeAcceptIrreversible(outcome: OutcomeHandle): void;
  outcomeForbidIrreversible(outcome: OutcomeHandle): void;
  outcomeAcceptOrdered(outcome: OutcomeHandle): void;
  close(handle: AdaptorHandle | DraftHandle | PreparedHandle | LogHandle | InventorySetHandle | InventorySnapshotHandle |
    InventoryScanHandle | InventoryCursorHandle): void;
  slotAssociationAnswer(slot: SlotHandle, sources: AssociationInput): boolean;
  slotAnswer(slot: SlotHandle, status?: number, headers?: readonly string[], body?: Uint8Array): boolean;
  slotSecret(slot: SlotHandle, secret: Uint8Array | null): void;
  /** Fails the slot, and gives the number of the call that it serves. */
  slotStaged(slot: SlotHandle): void;
  slotFail(slot: SlotHandle): number;
  fixturePool(pool: string, members: readonly (readonly [string, number | bigint])[]): Result<FixtureHandle>;
  fixtureVerified(fixture: FixtureHandle): FixtureHandle;
  fixtureAddMonitor(fixture: FixtureHandle, name: string, interval: number | bigint): boolean;
  fixtureRatio(fixture: FixtureHandle, pool: string, member: string): bigint | null;
  fixtureHasPassword(fixture: FixtureHandle, monitor: string): boolean;
  fixtureCounts(fixture: FixtureHandle): readonly [commits: number, writes: number];
  fixtureAddPortal(fixture: FixtureHandle, profile: string): boolean;
  fixtureServe(fixture: FixtureHandle, virtualServer: string, profile: string): boolean;
  fixtureVirtualProfiles(fixture: FixtureHandle, virtualServer: string): number;
  fixtureLocks(fixture: FixtureHandle): number;
  fixtureAnswer(fixture: FixtureHandle, slot: SlotHandle): boolean;
  callNew(limitMs: number): CallHandle;
  callId(call: CallHandle): number;
  callCancel(call: CallHandle): void;
  viewLinks(view: ViewHandle, at: ObjectIndex, field: string, through: string | null, kind: string | null): Result<RawLinks>;
  viewUsers(view: ViewHandle, at: ObjectIndex): Result<RawLinks>;
  viewCheckField(view: ViewHandle, at: ObjectIndex, field: string): Result<null>;
  viewCheckParts(view: ViewHandle, at: ObjectIndex, field: string, kind: string): Result<null>;
  observeHTTP(sync: true, ...input: HTTPProbeInput): Result<RawHTTPProbeEvidence>;
  observeHTTP(sync: false, ...input: HTTPProbeInput): Promise<Result<RawHTTPProbeEvidence>>;
  probeTLSHandshake(sync: true, endpoint: string, name: string, sendSNI: boolean, caPem: string,
    timeoutMs: number): Result<RawTLSHandshake>;
  probeTLSHandshake(sync: false, endpoint: string, name: string, sendSNI: boolean, caPem: string,
    timeoutMs: number): Promise<Result<RawTLSHandshake>>;
  inspectTLSHandshake(sync: true, endpoint: string, name: string, sendSNI: boolean, caPem: string,
    timeoutMs: number, dispatch: TLSInspectionDispatch): Result<RawTLSHandshake>;
  inspectTLSHandshake(sync: false, endpoint: string, name: string, sendSNI: boolean, caPem: string,
    timeoutMs: number, dispatch: TLSInspectionDispatch): Promise<Result<RawTLSHandshake>>;
  endTLSInspection(slot: SlotHandle, accepted: boolean): boolean;
  observeTLSServing(sync: true, rollout: TLSRollout, path: TLSServingPath, endpoint: string, caPem: string,
    timeoutMs: number, dispatch: TLSInspectionDispatch): Result<RawTLSHandshakeProof>;
  observeTLSServing(sync: false, rollout: TLSRollout, path: TLSServingPath, endpoint: string, caPem: string,
    timeoutMs: number, dispatch: TLSInspectionDispatch): Promise<Result<RawTLSHandshakeProof>>;
  finishTLSServing(slot: SlotHandle, attribution: TLSServingAttribution): boolean;
  tlsServingTrustRevision(caPem: string): Result<string>;
  tlsInspectionIO(slot: SlotHandle, sync: true, operation: number,
    value: number | Uint8Array | null): Result<number | Uint8Array | null>;
  tlsInspectionIO(slot: SlotHandle, sync: false, operation: number,
    value: number | Uint8Array | null): Promise<Result<number | Uint8Array | null>>;
  verifyTLSRollout(rollout: TLSRollout, inventory: TLSConfiguredInventory, proofs: readonly TLSHandshakeProof[],
    now: bigint): Result<RawTLSRolloutVerification>;
  viewCertificateExpiry(view: ViewHandle): Result<RawCertificateExpiry>;
  viewCertificateFindings(view: ViewHandle): Result<{
    readonly certificates: readonly (Omit<CertificateFinding, "expiresUnixNs"> & { readonly expires: RawCertificateTimestamp })[];
    readonly unread: readonly UnreadCertificateFile[];
  }>;
  viewSslProfileFindings(view: ViewHandle): Result<readonly SslProfileFinding[]>;
  viewCheckKind(view: ViewHandle, kind: string): Result<null>;
  viewCheckObject(view: ViewHandle, kind: string, name: string | null): Result<null>;
  viewVariable(view: ViewHandle, at: ObjectIndex, isDefault: boolean): Result<RawVariable>;
  viewVariableRange(view: ViewHandle, at: ObjectIndex): Result<RawVariableRange>;
  viewIsPair(certificateView: ViewHandle, certificate: ObjectIndex, keyView: ViewHandle, key: ObjectIndex): Result<boolean>;
  declaredView(document: string): Result<RawView>;
  documentView(engine: string, document: string): Result<RawView>;
  viewDocumentObject(view: ViewHandle, pointer: string, index: number): Result<RawKey | null>;
  viewDeclared(view: ViewHandle, index: number): Result<RawKey>;
  interfaceModule(module: string): Result<string>;
}

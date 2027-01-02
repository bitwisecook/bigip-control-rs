// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The browser package: what needs no device, over the WebAssembly module.

import { bindWorkloadAssociations } from "./browser-association.mjs";
import type { WorkloadAssociationBinding } from "./browser-association.mjs";
import { bindRrdArchiveVerifier } from "./browser-rrd-archive.mjs";
import type { RrdArchiveVerifier } from "./browser-rrd-archive.mjs";
import { bindWebAssembly } from "./adaptor/call.mjs";
import { bindLogReader } from "./adaptor/logs.mjs";
import type { LogOrigin, LogReader } from "./adaptor/logs.mjs";
import { argumentError } from "./adaptor/errors.mjs";
import { observation } from "./adaptor/wire-observation.mjs";
import type { WireObject } from "./adaptor/wire-observation.mjs";
import { keyFrom } from "./adaptor/key.mjs";
import type { Key, KeyRecord } from "./adaptor/key.mjs";
import { statisticsFacet } from "./adaptor/statistics.mjs";
import type { Statistics } from "./adaptor/statistics.mjs";
import { inventorySearchDocument } from "./driver/inventory-search.mjs";
import type { InventorySearchQuery } from "./driver/inventory-search.mjs";
import type { InventoryLink } from "./driver/inventory.mjs";
import { copiedObservation, viewOf } from "./adaptor/view.mjs";
import type { ObservedObject, View } from "./adaptor/view.mjs";

export { certificateExpiryInventory } from "./browser-certificate-expiry.mjs";
export { certificateFindings, sslProfileFindings } from "./browser-tls-findings.mjs";
export type {
  CertificateFinding, CertificateFindings, SslCipherSetting, SslProfileFinding, UnreadCertificateFile,
} from "./adaptor/tls-findings-types.mjs";
export type {
  CertificateExpiryInventory, CertificateExpiryState, CertificateFileExpiry,
  CertificateInventoryRefusal, CertificateUnreadReason,
} from "./adaptor/certificate-expiry.mjs";
export { importHTTPProbeEvidence, readHostedHTTPProbe } from "./browser-http-probe.mjs";
export type { HostedHTTPProbe, HTTPProbeSelection, HTTPProbeTrustPolicy } from "./browser-http-probe.mjs";
export type { HTTPProbeReceipt, HTTPProbeTarget } from "./transport/http-probe-receipt.mjs";
export type { HTTPProbeEvidence, HTTPProbeMethod, HTTPProbeProtocol, HTTPProbeVerifiedTrust }
  from "./transport/http-probe.mjs";
export { verifyTLSRollout } from "./browser-tls-rollout.mjs";
export type {
  TLSConfiguredInventory, TLSConfiguredSelection, TLSHandshakeProof, TLSLeafIdentity, TLSRequiredSelection,
  TLSRollout, TLSRolloutVerification, TLSScopeHold, TLSSelectionStatus, TLSSelectionVerification, TLSSelector,
  TLSServingPath,
} from "./adaptor/tls-rollout.mjs";
export { BrowserRestDriver } from "./browser-rest.mjs";
export type {
  BrowserConnectionReader, BrowserLookupOptions, BrowserPersistenceExchange, BrowserPersistenceReader,
} from "./browser-rest.mjs";
export type { PersistenceCount, PersistenceQuery } from "./adaptor/persistence.mjs";
export type {
  ConnectionEnd, ConnectionEndpoint, ConnectionLookup, ConnectionLookupSample, ConnectionReadTime, ConnectionRow,
  DeviceIdentity, EndpointMatch, LegCounters,
} from "./profile/profile.mjs";

export { AssociationEstate } from "./browser-association.mjs";
export type { WorkloadAssociationBinding, WorkloadAssociationIndex } from "./browser-association.mjs";
export type {
  AssociationLookup, AssociationObject, AssociationReport, AssociationResolver,
  AssociationSource, WorkloadAssociation, WorkloadId,
} from "./adaptor/association.mjs";
export { importRrdArchive, readHostedRrdArchive } from "./browser-rrd-archive.mjs";
export type { HostedRrdArchiveReader, RrdArchiveCapture, RrdArchiveVerifier } from "./browser-rrd-archive.mjs";
export type { RrdArchive, RrdArchiveConsistency, RrdArchiveOrigin, RrdArchiveReceipt, RrdArchiveRequest }
  from "./profile/rrd-archive.mjs";
export { decodeRrdHistory, readHostedRrdHistory } from "./browser-rrd.mjs";
export type { HostedRrdReader } from "./browser-rrd.mjs";
export type { RrdDataset, RrdHistory, RrdQuery, RrdRow, RrdSample } from "./driver/rrd.mjs";
export { BrowserInventorySet } from "./browser-inventory.mjs";
export type {
  BrowserInventoryExchange, BrowserInventoryIdentity, BrowserInventoryModule, BrowserInventoryNative,
  BrowserInventoryOptions as BrowserInventorySetOptions,
} from "./browser-inventory.mjs";
export type { InventoryRequest, InventoryScope, RestInventory } from "./driver/inventory.mjs";
export { planRelease } from "./application/application.mjs";
export { Declaration, DeclaredPlan } from "./driver/declared.mjs";
export { Route } from "./driver/rest.mjs";
export { readProjectedInventory } from "./driver/browser-inventory.mjs";
export type { BrowserInventoryOptions, InventoryAppliance, InventoryExchange, WasmInventoryModule } from "./driver/browser-inventory.mjs";
export { BigipError, InvalidError, InvalidRangeError, isBigipError } from "./adaptor/errors.mjs";
export { importEncryptedUCSReceipt, readHostedEncryptedUCS } from "./browser-ucs.mjs";
export type { EncryptedUCSReceipt, EncryptedUCSRequest } from "./adaptor/ucs-download.mjs";
export type {
  EncryptedUCSEvidence, EncryptedUCSReview, HostedEncryptedUCSReader, HostedEncryptedUCSReceipt, HostedEncryptedUCSRequest,
} from "./browser-ucs.mjs";
export { EstateFixture, EstateObjectId, estateSecrets } from "./estate/estate.mjs";
export { Endpoint, Folder, MonitorPolicy, ObjectPath, ProbeTarget } from "./model/_values.mjs";
export { DecodedBytecode, RuleTiming, disassemble, replay } from "./profile/profile.mjs";
export { SecretMap, SecretToken } from "./secret/secret.mjs";
export type { Statistics, StatisticObject, StatisticSample, StatisticValue } from "./adaptor/statistics.mjs";
export type { InventorySearchCriterion, InventorySearchQuery, InventorySearchValue } from "./driver/inventory-search.mjs";
export type { InventoryLink, InventoryLinkReason } from "./driver/inventory.mjs";
export type { Key, KeyRecord } from "./adaptor/key.mjs";
export type {
  Field, FieldRecord, ObjectClassification, ObservedObject, ObservedObjectRecord, Value, ValueRecord, View, ViewRecord,
} from "./adaptor/view.mjs";

/** Management drivers that the browser package has. */
export const driverCapabilities = Object.freeze({
  /** Reads the bytes of an SCF, a decrypted UCS or a QKView. */
  archive: "read-only",
  /** The general iControl REST driver requires a native host. */
  rest: "native-host-required",
  /** Reads one scoped REST collection through a caller-supplied browser exchange. */
  projectedInventory: "host-exchange",
  /** Scoped connection reads over Fetch on a configured HTTPS origin. */
  connectionLookup: "read-only",
  /** Scoped persistence counts projected on the configured HTTPS appliance. */
  persistenceCount: "read-only",
  /** Bounded projected inventory through an explicitly configured browser HTTPS origin. */
  inventory: "read-only",
  /** General remote tmsh commands require a native host. */
  tmsh: "native-host-required",
} as const);

/**
 * Registers the protocol function for the typed browser helpers.
 *
 * @remarks
 * Await initialisation of the Wasm module first. Then call this function once for that
 * instance with its `invoke` export. Registration is synchronous and changes the
 * helper's binding in the current JavaScript module. The typed parsing and planning
 * calls that use this function operate on the supplied data. Supply the initialized
 * module’s `verifyRrdArchive` export in options to enable binary RRD imports.
 *
 * <a id="browser-module-protocol-diagram"></a>
 *
 * [![Typed helpers use the initialised Wasm protocol function.](../diagrams/wire-protocol-flow.svg)](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/invoke.html#wasm-protocol-layers)
 *
 * [Browser manual](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/README.html) ·
 * [Versioned request and response](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/invoke.html) ·
 * [Handle browser errors](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/checked-execution.html#read-the-error-record)
 *
 * <a id="browser-module-example"></a>
 *
 * ### Initialise the helpers before parsing
 * Use this complete module as the entry point of a browser bundler project with
 * `bigip-control-wasm` installed. It prints the rule mode and minimum, followed by
 * the parsed destination.
 *
 * [Download the complete example](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/examples/model/endpoint.mjs).
 *
 * {@includeCode ../wasm/examples/model/endpoint.mjs}
 */
export function useModule(
  invoke: (request: string) => string, options?: {
    readonly verifyRrdArchive?: RrdArchiveVerifier;
    readonly workloadAssociations?: WorkloadAssociationBinding;
  },
): void {
  if (typeof invoke !== "function") throw argumentError("expected the invoke export of the WebAssembly module");
  const verify = options?.verifyRrdArchive;
  if (verify !== undefined && typeof verify !== "function") {
    throw argumentError("expected the verifyRrdArchive export of the WebAssembly module");
  }
  bindWorkloadAssociations(options?.workloadAssociations);
  bindWebAssembly(invoke);
  bindRrdArchiveVerifier(verify);
}

/**
 * Copies a Wasm key or its plain fields into a JavaScript key for a view lookup.
 *
 * @remarks
 * Copy the key before giving a `NativeKey` to `NativeDevice.loadView`. That call
 * consumes the native handles in its key array. The JavaScript key stays usable
 * afterwards and identifies the same kind, path and parent. Use it with
 * {@link View.observation} on a view returned by {@link loadedView}.
 *
 * <a id="browser-key-evidence-diagram"></a>
 *
 * [![The lookup keeps the object identity with its loaded view.](../../docs/guides/observation-flow.svg)](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/archive-observation.html#browser-archive-observation-diagram)
 *
 * [Object identity](https://bitwisecook.github.io/bigip-control-rs/docs/design/naming.html#identity) ·
 * [Read a saved topology](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/archive-observation.html)
 *
 * <a id="browser-copy-key-example"></a>
 *
 * ### Copy the key before reading
 * With an open archive device, copy the key first and use it after the load.
 *
 * ```javascript
 * const nativeKey = device.key("ltm/virtual", "/Tenant/App/checkout");
 * const key = objectKey(nativeKey);
 * const native = device.loadView(null, [nativeKey], "[]", false);
 * try {
 *   console.log(loadedView(native).observation(key)?.presence);
 * } finally {
 *   native.free();
 * }
 * ```
 *
 * Expect `present` for the shared SCF. Use the
 * [complete browser example](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/examples/adaptor/copied-observation.mjs)
 * to open the archive and release its other handles.
 */
export function objectKey(
  key: { readonly kind: string; readonly name?: string | null; readonly parent?: KeyRecord | null },
): Key {
  return keyFrom(key);
}

/**
 * Copies a `NativeView` into an immutable JavaScript {@link View}.
 *
 * @remarks
 * Call this function while the native view is valid. The returned view owns its
 * copied [observations](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Observation) and remains
 * usable after you free the native view. This call is synchronous. Reading the
 * returned values does not refresh the source or send requests. The page can
 * retain the copy for as long as it keeps a JavaScript reference to it.
 *
 * Use {@link View.observation} to look up a key. An `undefined` result means the view has
 * no entry. If it has an observation, check {@link ObservedObject.presence}
 * for `present`, `absent` or `unknown` before using its fields.
 *
 * <a id="browser-copied-view-diagram"></a>
 *
 * [![An explicit load returns evidence for one view.](../../docs/guides/observation-flow.svg)](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/archive-observation.html#browser-archive-observation-diagram)
 *
 * [View](https://bitwisecook.github.io/bigip-control-rs/wasm-api/interfaces/View.html) ·
 * [Read and interpret archive observations](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/archive-observation.html)
 *
 * <a id="browser-copied-view-example"></a>
 *
 * ### Keep an observation after freeing its handles
 * Await `inspectListener(file)` with a browser `File` for `fixtures/archive-objects.scf`.
 * The example awaits Wasm initialisation and reads the selected file with `file.arrayBuffer()`.
 * It then loads and copies the native view synchronously. After the native handles are freed,
 * the promise fulfils with the view's entry for the key. For the shared SCF, presence is `present`.
 * A failed file or archive read rejects the promise. A native refusal can provide
 * an [error record](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/checked-execution.html#read-the-error-record).
 *
 * In the example, {@link objectKey} copies the identity before the native load consumes it.
 * {@link loadedView} copies the loaded evidence before the `finally` block frees the handles.
 * [Download the complete example](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/examples/adaptor/copied-observation.mjs) ·
 * [Complete browser archive scenario](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/archive-observation.html#run-the-complete-browser-example)
 *
 * {@includeCode ../wasm/examples/adaptor/copied-observation.mjs}
 */
export function loadedView(view: { document(): string }): View {
  const { authority, objects } = JSON.parse(view.document()) as { authority: string; objects: readonly WireObject[] };
  return viewOf({ authority, observations: objects.map(object => observation(object)) });
}

/**
 * Copy the tagged rows of a WebAssembly inventory page into immutable observations.
 * The copy stays usable after the page, scan and original view are freed.
 */
export function inventoryRows(page: { document(): string }): readonly ObservedObject[] {
  const rows = JSON.parse(page.document()) as readonly WireObject[];
  return Object.freeze(rows.map(row => copiedObservation(observation(row))));
}

/** Start a paged local search from a retained view or an imported snapshot. */
export function searchInventory<Scan>(
  snapshot: { search(query: string): Scan }, query: InventorySearchQuery,
): Scan {
  return snapshot.search(inventorySearchDocument(query));
}

/** Resolve a direct link in an imported inventory snapshot. */
export function inventoryLink(
  snapshot: { link(kind: string, name: string, field: string): string }, key: Key, field: string,
): InventoryLink {
  if (key.parent !== null) throw argumentError("projected inventory links require a top-level key");
  const link = JSON.parse(snapshot.link(key.kind, key.name, field)) as
    | { reason: "resolved"; observation: WireObject }
    | { reason: "not-configured" | "not-found" | "not-loaded"; observation: null };
  return link.reason === "resolved"
    ? { reason: link.reason, observation: copiedObservation(observation(link.observation)) }
    : link;
}

/** Joins saved tmstat segments to a retained configuration view from the WebAssembly module. */
export function readSavedStatistics<Segments>(
  view: { statistics(kind: string, segments: Segments): string }, kind: string, segments: Segments,
): Statistics {
  return statisticsFacet(view.statistics(kind, segments));
}

export { logKinds } from "./adaptor/logs.mjs";
export type { LogBatch, LogEvidence, LogKind, LogOrigin, LogReader } from "./adaptor/logs.mjs";

/** The initialized Wasm module exposing the log reader. */
export interface WasmLogModule {
  readonly NativeLogReader: new (
    source: string, authority: string, member: string, version: string, build: string,
  ) => {
    push(bytes: Uint8Array, receivedAtMs: bigint): string;
    interrupted(receivedAtMs: bigint): string;
    free(): void;
  };
}

/** Decode log bytes from a trusted host using an explicitly supplied Wasm module. */
export function openLogReader(origin: LogOrigin, module: WasmLogModule): LogReader {
  return bindLogReader(origin, ({ source, authority, member, version, build }) => {
    const reader = new module.NativeLogReader(source, authority, member, version, build);
    return {
      push: (bytes, receivedAtMs) => JSON.parse(reader.push(bytes, BigInt(receivedAtMs))),
      interrupted: receivedAtMs => JSON.parse(reader.interrupted(BigInt(receivedAtMs))),
      close: () => reader.free(),
    };
  });
}

export { reviewTCPConnection } from "./driver/tcp-receipt.mjs";
export type { TCPConnectionReceipt, TCPConnectionReview, TCPConnectionScope, TCPConnectionSelection } from "./driver/tcp-receipt.mjs";
export { importTCPConnectionEvidence, readHostedTCPConnection } from "./browser-tcp-evidence.mjs";
export type { HostedTCPConnection, TCPConnectionEvidence } from "./browser-tcp-evidence.mjs";
export type { TCPConnection, TCPListenerScope, TCPMatch, TCPOwnerScope, TCPSample, TCPTuple } from "./driver/tcp.mjs";

export { importTLSHandshakeEvidence, readHostedTLSHandshake } from "./browser-tls-handshake.mjs";
export type { HostedTLSHandshake, TLSHandshakeEvidence } from "./browser-tls-handshake.mjs";
export { reviewTLSHandshake } from "./transport/tls-handshake-receipt.mjs";
export type { TLSSNIMode } from "./transport/tls-handshake.mjs";
export type { TLSHandshakeReceipt, TLSHandshakeReview, TLSHandshakeSelection, TLSHandshakeTarget }
  from "./transport/tls-handshake-receipt.mjs";

export { reviewTLSListener } from "./driver/tls-listener-receipt.mjs";
export type { TLSListenerBinding, TLSListenerReceipt, TLSListenerReview, TLSListenerSelection } from "./driver/tls-listener-receipt.mjs";
export { importTLSListenerEvidence, readHostedTLSListener } from "./browser-tls-listener.mjs";
export type { HostedTLSListener, TLSListenerEvidence } from "./browser-tls-listener.mjs";

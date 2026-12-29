// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The browser package: what needs no device, over the WebAssembly module.

import { bindWebAssembly } from "./adaptor/call.mjs";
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

export { planRelease } from "./application/application.mjs";
export { Declaration, DeclaredPlan } from "./driver/declared.mjs";
export { Route } from "./driver/rest.mjs";
export { BigipError, isBigipError } from "./adaptor/errors.mjs";
export { EstateFixture, EstateObjectId, estateSecrets } from "./estate/estate.mjs";
export { Endpoint, Folder, MonitorPolicy, ObjectPath } from "./model/_values.mjs";
export { DecodedBytecode, RuleTiming, disassemble, replay } from "./profile/profile.mjs";
export { SecretMap, SecretToken } from "./secret/secret.mjs";
export type { Statistics, StatisticObject, StatisticSample, StatisticValue } from "./adaptor/statistics.mjs";
export type { InventorySearchCriterion, InventorySearchQuery, InventorySearchValue } from "./driver/inventory-search.mjs";
export type { InventoryLink, InventoryLinkReason } from "./driver/inventory.mjs";
export type { Key, KeyRecord } from "./adaptor/key.mjs";
export type {
  Field, FieldRecord, ObservedObject, ObservedObjectRecord, Value, ValueRecord, View, ViewRecord,
} from "./adaptor/view.mjs";

/** Management drivers that the browser package has. */
export const driverCapabilities = Object.freeze({
  /** Reads the bytes of an SCF, a decrypted UCS or a QKView. */
  archive: "read-only",
  /** iControl REST connections are possible only from a native host. */
  rest: "native-host-required",
  /** Remote tmsh commands are possible only from a native host. */
  tmsh: "native-host-required",
} as const);

/**
 * Registers the protocol function for the typed browser helpers.
 *
 * @remarks
 * Await initialisation of the Wasm module first. Then call this function once for that
 * instance with its `invoke` export. Registration is synchronous and changes the
 * helper's binding in the current JavaScript module. The typed parsing and planning
 * calls that use this function operate on the supplied data.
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
export function useModule(invoke: (request: string) => string): void {
  if (typeof invoke !== "function") throw argumentError("expected the invoke export of the WebAssembly module");
  bindWebAssembly(invoke);
}

/**
 * Copies a Wasm key or its plain fields into a JavaScript key for a view lookup.
 *
 * @remarks
 * Copy the key before giving a `NativeKey` to `NativeDevice.loadView`. That call
 * consumes the native handles in its key array. The JavaScript key stays usable
 * afterwards and identifies the same kind, path and parent. Use it with
 * {@link View.get} on a view returned by {@link loadedView}.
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
 *   console.log(loadedView(native).get(key)?.presence);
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
 * Use {@link View.get} to look up a key. An `undefined` result means the view has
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
  return viewOf({ authority, observations: objects.map(observation) });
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

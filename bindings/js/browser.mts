// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The browser package: what needs no device, over the WebAssembly module.

import { bindWebAssembly } from "./adaptor/call.mjs";
import { argumentError } from "./adaptor/errors.mjs";
import type { RawKey, RawObject } from "./adaptor/host.mjs";
import { keyFrom } from "./adaptor/key.mjs";
import type { Key, KeyRecord } from "./adaptor/key.mjs";
import { statisticsFacet } from "./adaptor/statistics.mjs";
import type { Statistics } from "./adaptor/statistics.mjs";
import { viewOf } from "./adaptor/view.mjs";
import type { Field, Value, View } from "./adaptor/view.mjs";

export { BrowserRestDriver } from "./browser-rest.mjs";
export type { BrowserConnectionReader, BrowserLookupOptions, BrowserPersistenceReader } from "./browser-rest.mjs";
export type { PersistenceCount, PersistenceQuery } from "./adaptor/persistence.mjs";
export type { ConnectionLookup, ConnectionLookupSample, DeviceIdentity } from "./profile/profile.mjs";
export { planRelease } from "./application/application.mjs";
export { Declaration, DeclaredPlan } from "./driver/declared.mjs";
export { Route } from "./driver/rest.mjs";
export { BigipError, isBigipError } from "./adaptor/errors.mjs";
export { EstateFixture, EstateObjectId, estateSecrets } from "./estate/estate.mjs";
export { Endpoint, Folder, MonitorPolicy, ObjectPath } from "./model/_values.mjs";
export { DecodedBytecode, RuleTiming, disassemble, replay } from "./profile/profile.mjs";
export { SecretMap, SecretToken } from "./secret/secret.mjs";
export type { Statistics, StatisticObject, StatisticSample, StatisticValue } from "./adaptor/statistics.mjs";
export type { Key, KeyRecord } from "./adaptor/key.mjs";
export type {
  Field, FieldRecord, ObservedObject, ObservedObjectRecord, Value, ValueRecord, View, ViewRecord,
} from "./adaptor/view.mjs";

/** Management drivers that the browser package has. */
export const driverCapabilities = Object.freeze({
  /** Reads the bytes of an SCF, a decrypted UCS or a QKView. */
  archive: "read-only",
  /** The general iControl REST driver requires a native host. */
  rest: "native-host-required",
  /** Scoped connection reads over Fetch on a configured HTTPS origin. */
  connectionLookup: "read-only",
  /** Scoped persistence counts projected on the configured HTTPS appliance. */
  persistenceCount: "read-only",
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

type WireValue =
  | { readonly type: "integer"; readonly value: string }
  | { readonly type: "list"; readonly value: readonly WireValue[] }
  | Exclude<Value, { type: "integer" | "list" }>;

type WireField =
  | { readonly state: "known"; readonly value: WireValue }
  | { readonly state: "opaque"; readonly raw: string | null }
  | { readonly state: "null" | "unset" | "unread" };

interface WireObject {
  readonly key: RawKey;
  readonly source: string;
  readonly presence: RawObject["presence"];
  readonly revision: string | null;
  readonly fields: Readonly<Record<string, WireField>>;
  readonly parts: readonly (readonly [string, WireObject])[];
}

function value(raw: WireValue): Value {
  switch (raw.type) {
    case "integer": return { type: "integer", value: BigInt(raw.value) };
    case "list": return { type: "list", items: raw.value.map(value), text: null };
    default: return raw;
  }
}

function field([name, raw]: [string, WireField]): Field {
  switch (raw.state) {
    case "known": return { name, state: "known", value: value(raw.value) };
    case "opaque": return { name, state: "opaque", text: raw.raw };
    default: return { name, state: raw.state };
  }
}

function observation({ key, source, presence, revision, fields, parts }: WireObject): RawObject {
  return {
    key, source, presence, revision: revision === null ? null : BigInt(revision),
    fields: Object.entries(fields).map(field), parts: parts.map(([name, part]) => [name, observation(part)]),
  };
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

/** Joins saved tmstat segments to a retained configuration view from the WebAssembly module. */
export function readSavedStatistics<Segments>(
  view: { statistics(kind: string, segments: Segments): string }, kind: string, segments: Segments,
): Statistics {
  return statisticsFacet(view.statistics(kind, segments));
}

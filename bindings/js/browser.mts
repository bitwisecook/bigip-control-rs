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
  /** iControl REST connections are possible only from a native host. */
  rest: "native-host-required",
  /** Remote tmsh commands are possible only from a native host. */
  tmsh: "native-host-required",
} as const);

/** Gives the `invoke` export of the initialised WebAssembly module to this package. Call it before the other names. */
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

/** The key of a `NativeKey`, for a loaded view. */
export function objectKey(
  key: { readonly kind: string; readonly name?: string | null; readonly parent?: KeyRecord | null },
): Key {
  return keyFrom(key);
}

/** Copies a `NativeView` into a view that never changes. The view stays usable after `free()` of the native view. */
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

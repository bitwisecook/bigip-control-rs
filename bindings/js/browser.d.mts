// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { Statistics } from "./adaptor/device.mjs";
import type { Key, KeyRecord } from "./adaptor/key.mjs";
import type { View } from "./adaptor/view.mjs";

export { planRelease } from "./application/index.mjs";
export { Declaration, DeclaredPlan, Route } from "./driver/index.mjs";
export { BigipError, isBigipError } from "./adaptor/errors.mjs";
export { EstateFixture, EstateObjectId, estateSecrets } from "./estate/index.mjs";
export { Endpoint, Folder, MonitorPolicy, ObjectPath } from "./model/index.mjs";
export { DecodedBytecode, RuleTiming, disassemble, replay } from "./profile/index.mjs";
export { SecretMap, SecretToken } from "./secret/index.mjs";
export type { Statistics, StatisticObject, StatisticSample, StatisticValue } from "./adaptor/device.mjs";
export type { Key, KeyRecord } from "./adaptor/key.mjs";
export type { Field, FieldRecord, ObservedObject, ObservedObjectRecord, Value, ValueRecord, View, ViewRecord } from "./adaptor/view.mjs";

/** Management drivers that the browser package has. */
export const driverCapabilities: {
  /** Reads the bytes of an SCF, a decrypted UCS or a QKView. */
  readonly archive: "read-only";
  /** iControl REST connections are possible only from a native host. */
  readonly rest: "native-host-required";
  /** Remote tmsh commands are possible only from a native host. */
  readonly tmsh: "native-host-required";
};

/** Gives the `invoke` export of the initialised WebAssembly module to this package. Call it before the other names. */
export function useModule(invoke: (request: string) => string): void;

/** The key of a `NativeKey`, for a loaded view. */
export function objectKey(
  key: { readonly kind: string; readonly name?: string | null; readonly parent?: KeyRecord | null },
): Key;

/** Copies a `NativeView` into a view that never changes. The view stays usable after `free()` of the native view. */
export function loadedView(view: { document(): string }): View;

/** Joins saved tmstat segments to a retained configuration view from the WebAssembly module. */
export function readSavedStatistics<Segments>(view: { statistics(kind: string, segments: Segments): string },
                                              kind: string, segments: Segments): Statistics;

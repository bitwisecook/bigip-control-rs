// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { bindWebAssembly } from "./adaptor/call.mjs";
import { keyFrom } from "./adaptor/key.mjs";
import { statisticsFacet } from "./adaptor/statistics.mjs";
import { View } from "./adaptor/view.mjs";
import { argumentError } from "./adaptor/errors.mjs";

export { planRelease } from "./application/application.mjs";
export { Declaration, DeclaredPlan } from "./driver/declared.mjs";
export { Route } from "./driver/rest.mjs";
export { BigipError, isBigipError } from "./adaptor/errors.mjs";
export { EstateFixture, EstateObjectId, estateSecrets } from "./estate/estate.mjs";
export { Endpoint, Folder, MonitorPolicy, ObjectPath } from "./model/_values.mjs";
export { DecodedBytecode, RuleTiming, disassemble, replay } from "./profile/profile.mjs";
export { SecretMap, SecretToken } from "./secret/secret.mjs";

/** Management drivers that the browser package has. */
export const driverCapabilities = Object.freeze({
  archive: "read-only",
  rest: "native-host-required",
  tmsh: "native-host-required",
});

/**
 * Gives the initialised WebAssembly module to this package. Call it one time, before the other names.
 * @param {function(string): string} invoke The `invoke` export of the module.
 */
export function useModule(invoke) {
  if (typeof invoke !== "function") throw argumentError("expected the invoke export of the WebAssembly module");
  bindWebAssembly(invoke);
}

function value(raw) {
  switch (raw.type) {
  case "integer": return { type: "integer", value: BigInt(raw.value) };
  case "list": return { type: "list", items: raw.value.map(value), text: null };
  default: return raw;
  }
}

function field([name, raw]) {
  switch (raw.state) {
  case "known": return { name, state: "known", value: value(raw.value) };
  case "opaque": return { name, state: "opaque", text: raw.raw };
  default: return { name, state: raw.state };
  }
}

function observation({ key, source, presence, revision, fields, parts }) {
  return {
    key, source, presence, revision: revision === null ? null : BigInt(revision),
    fields: Object.entries(fields).map(field), parts: parts.map(([name, part]) => [name, observation(part)]),
  };
}

/** The key of a `NativeKey`, for a loaded view. */
export function objectKey(key) { return keyFrom(key); }

/**
 * Copies a `NativeView` into a view that never changes. The view stays usable after `free()` of the native view.
 * @param {{document(): string}} native View from `NativeDevice.loadView`.
 * @returns {View}
 */
export function loadedView(native) {
  const { authority, objects } = JSON.parse(native.document());
  return new View({ authority, observations: objects.map(observation) });
}

/** Reads a statistics facet from saved tmstat segments and a retained WebAssembly view. */
export function readSavedStatistics(view, kind, segments) {
  return statisticsFacet(view.statistics(kind, segments));
}

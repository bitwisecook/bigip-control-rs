// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import "./adaptor/native.mjs";
import { offline } from "./adaptor/call.mjs";

export { BindingError } from "./errors.mjs";
export * from "./transport/index.mjs";
export * from "./driver/index.mjs";
export * from "./model/index.mjs";
export * from "./adaptor/index.mjs";
export * from "./baseline/index.mjs";
export * from "./workload/index.mjs";
export * from "./application/index.mjs";
export * from "./estate/index.mjs";
export * from "./secret/index.mjs";
export * from "./profile/index.mjs";

/**
 * Run one operation of the binding protocol that needs no device, in this process.
 * @example
 * import { invoke } from "bigip-control";
 * const policy = invoke("monitor_policy", "/Common/tcp");
 * console.log(policy.monitors);
 * @throws {BindingError} The library rejected the operation.
 * @param {string} operation Operation name.
 * @param {unknown} input Input of the operation. It must be serialisable as JSON.
 * @returns {unknown} Result without its envelope.
 */
export function invoke(operation, input) { return offline(operation, input); }

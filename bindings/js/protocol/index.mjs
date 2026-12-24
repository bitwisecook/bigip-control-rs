// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import "../adaptor/native.mjs";
import { offline, respond as reply } from "../adaptor/call.mjs";
import { argumentError } from "../adaptor/errors.mjs";

/**
 * Run one operation of the binding protocol that needs no device, in this process. This is for a tool that speaks the
 * protocol, such as a bridge to another language. A program uses the classes of `bigip-control`.
 * @example
 * import { invoke } from "bigip-control/protocol";
 * const policy = invoke("monitor_policy", "/Common/tcp");
 * console.log(policy.monitors);
 * @throws {BigipError} The library refused the operation.
 * @param {string} operation Operation name.
 * @param {unknown} input Input of the operation. It must be serialisable as JSON.
 * @returns {unknown} Result without its envelope.
 */
export function invoke(operation, input) { return offline(operation, input); }

/**
 * Answer one request of the binding protocol as it is on the wire. A refusal is a part of the reply, so this throws
 * only if `request` is not text or the module cannot run.
 * @param {string} request JSON text of the request.
 * @returns {string} JSON text of the reply, with `version` and `result` or `error`.
 */
export function respond(request) {
  if (typeof request !== "string") throw argumentError("a request is the JSON text of an envelope");
  return reply(request);
}

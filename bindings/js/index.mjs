// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { spawnSync } from "node:child_process";

/** A rejected BIG-IP operation, with a stable code and diagnostic. */
export class BindingError extends Error {
  /**
   * @param {string} code Machine-readable rejection code.
   * @param {string} message Diagnostic returned by the operation.
   */
  constructor(code, message) {
    super(message);
    /** Machine-readable rejection code. @type {string} */
    this.code = code;
  }
}

/**
 * Execute an offline request using bigip-control-bridge.
 * @example
 * import { invoke } from "./index.mjs";
 * const policy = invoke("monitor_policy", "/Common/tcp");
 * console.log(policy.monitors);
 * @throws {BindingError} The operation returned a rejection.
 * @throws {Error} The process failed or returned an invalid response.
 * @param {string} operation Registered operation name.
 * @param {unknown} input Operation-specific data.
 * @param {object} [options] Process settings.
 * @param {string} [options.executable=bigip-control-bridge] Executable path or program name.
 * @param {number} [options.timeout=30000] Timeout in milliseconds.
 * @returns {unknown} Parsed result.
 */
export function invoke(operation, input, { executable = "bigip-control-bridge", timeout = 30000 } = {}) {
  const run = spawnSync(executable, ["binding"], {
    input: JSON.stringify({ version: 1, operation, input }),
    encoding: "utf8",
    timeout,
    maxBuffer: 64 * 1024 * 1024,
  });
  if (run.error) throw run.error;
  if (run.status !== 0) throw new Error(run.stderr.trim() || "bigip-control-bridge binding failed");
  const envelope = JSON.parse(run.stdout);
  if (envelope?.version !== 1 || ("result" in envelope) === ("error" in envelope)) {
    throw new Error("Invalid BIG-IP response envelope");
  }
  if (envelope.error) throw new BindingError(envelope.error.code, envelope.error.message);
  return envelope.result;
}

export * from "./management.mjs";
import { ManagementClient } from "./management.mjs";

/**
 * Create a layered Node.js client over the installed BIG-IP bridge.
 * @param {object} [options] Settings forwarded to the process carrier.
 * @param {string} [options.executable] Explicit path to bigip-control-bridge.
 * @param {number} [options.timeout] Deadline for each request in milliseconds.
 * @returns {ManagementClient} Client that converts protocol results into native objects.
 */
export function createClient(options) {
  return new ManagementClient((operation, input) => invoke(operation, input, options));
}

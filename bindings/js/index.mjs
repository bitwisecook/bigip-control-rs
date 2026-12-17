// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { spawnSync } from "node:child_process";
import { ManagementClient } from "./client.mjs";
import { openEnvelope } from "./errors.mjs";

export { BindingError } from "./errors.mjs";
export { ManagementClient };
export * from "./transport/index.mjs";
export * from "./driver/index.mjs";
export * from "./model/index.mjs";
export * from "./adaptor/index.mjs";
export * from "./application/index.mjs";
export * from "./estate/index.mjs";
export * from "./secret/index.mjs";
export * from "./profile/index.mjs";

/**
 * Run one operation in a new bigip-control-bridge process. The call blocks until the process stops.
 * @example
 * import { invoke } from "./index.mjs";
 * const policy = invoke("monitor_policy", "/Common/tcp");
 * console.log(policy.monitors);
 * @throws {BindingError} The library rejected the operation.
 * @throws {Error} The process failed, or its response is not valid.
 * @param {string} operation Operation name.
 * @param {unknown} input Input of the operation. It must be serialisable as JSON.
 * @param {object} [options] Process settings.
 * @param {string} [options.executable=bigip-control-bridge] Path, or name of a program on PATH.
 * @param {number} [options.timeout] Timeout of the process in milliseconds. By default there is
 * no limit, because each driver has its own.
 * @returns {unknown} Result without its envelope.
 */
export function invoke(operation, input, { executable = "bigip-control-bridge", timeout } = {}) {
  const run = spawnSync(executable, ["binding"], {
    input: JSON.stringify({ version: 1, operation, input }),
    encoding: "utf8",
    timeout,
    maxBuffer: 64 * 1024 * 1024,
  });
  if (run.error) throw run.error;
  if (run.status !== 0) throw new Error(run.stderr.trim() || "bigip-control-bridge binding failed");
  return openEnvelope(run.stdout);
}

/**
 * Create a Node.js client that uses the installed bigip-control-bridge.
 * @param {object} [options] Process settings for each request.
 * @param {string} [options.executable] Path to bigip-control-bridge.
 * @param {number} [options.timeout] Timeout of each process in milliseconds. One read can use more than
 * one request, so it can continue for longer than the timeout of the driver.
 * @returns {ManagementClient} Client that returns native objects.
 */
export function createClient(options) {
  return new ManagementClient((operation, input) => invoke(operation, input, options));
}

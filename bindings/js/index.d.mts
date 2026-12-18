// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { MonitorPolicy } from "./adaptor/index.mjs";
import type { ApplicationPlan, Release } from "./application/index.mjs";
import type { ManagementClient } from "./client.mjs";
import type { DeclaredFailure } from "./driver/index.mjs";
import type { EstateInput, PreviewStep } from "./estate/index.mjs";
import type { Disassembly, Replay, ReplayInput } from "./profile/index.mjs";

export * from "./client.mjs";
export * from "./transport/index.mjs";
export * from "./driver/index.mjs";
export * from "./model/index.mjs";
export * from "./adaptor/index.mjs";
export * from "./application/index.mjs";
export * from "./estate/index.mjs";
export * from "./secret/index.mjs";
export * from "./profile/index.mjs";

/** Settings for the local bigip-control-bridge process. */
export interface Options {
  /** Absolute executable path or program on PATH. Defaults to `bigip-control-bridge`. */
  executable?: string;
  /** Milliseconds allowed for the process. By default there is no limit. */
  timeout?: number;
}

/** The library rejected an operation. A process or JSON failure is an ordinary Error. */
export class BindingError extends Error {
  /** The code of the protocol, such as `driver_error`. Deprecated: read `record.code` and `record.class`. */
  readonly code: string;
  /** Fields of the error, or null. Only the operations on declared applications give them. */
  readonly detail: DeclaredFailure | null;
  /** The whole error as the bridge gave it, with the code and the class of the taxonomy, or null. */
  readonly record: Record<string, unknown> | null;
  constructor(
    code: string, message: string, detail?: DeclaredFailure | null,
    options?: { cause?: unknown; record?: Record<string, unknown> },
  );
}

/**
 * Parse a tmsh monitor expression.
 *
 * @example
 * ```ts
 * const answer = invoke("monitor_policy", "/Common/tcp");
 * if (answer.mode === "all_of") console.log(answer.monitors);
 * ```
 */
export function invoke(operation: "monitor_policy", input: string, options?: Options): MonitorPolicy;
/** Compare a manifest with the observations. The steps are in dependency order. */
export function invoke(operation: "estate_preview", input: EstateInput, options?: Options): PreviewStep[];
/** Validate and plan a release. This applies no stage. */
export function invoke(operation: "application_plan", input: Release, options?: Options): ApplicationPlan;
/** Replay captured profiler records for one virtual server, iRule and event. */
export function invoke(operation: "profile_replay", input: ReplayInput, options?: Options): Replay;
/** Decode one captured bytecode record. The input is the JSON text of a `BytecodeRecord`. */
export function invoke(operation: "profile_disassemble", input: string, options?: Options): Disassembly;

/** Create a Node.js client that uses the installed bigip-control-bridge. The options apply to each request. */
export function createClient(options?: Options): ManagementClient;

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { ApplicationPlan, Release } from "./application/index.mjs";
import type { EstateInput, PreviewStep } from "./estate/index.mjs";
import type { MonitorPolicyFields } from "./model/index.mjs";
import type { Disassembly, Replay, ReplayInput } from "./profile/index.mjs";

export * from "./errors.mjs";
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
 * Run one operation of the binding protocol that needs no device, in this process. This overload parses a tmsh monitor
 * expression. A `BindingError` means that the library rejected the operation.
 *
 * @example
 * ```ts
 * const answer = invoke("monitor_policy", "/Common/tcp");
 * if (answer.mode === "all_of") console.log(answer.monitors);
 * ```
 */
export function invoke(operation: "monitor_policy", input: string): MonitorPolicyFields;
/** Compare a manifest with the observations. The steps are in dependency order. */
export function invoke(operation: "estate_preview", input: EstateInput): PreviewStep[];
/** Validate and plan a release. This applies no stage. */
export function invoke(operation: "application_plan", input: Release): ApplicationPlan;
/** Replay captured profiler records for one virtual server, iRule and event. */
export function invoke(operation: "profile_replay", input: ReplayInput): Replay;
/** Decode one captured bytecode record. The input is the JSON text of a `BytecodeRecord`. */
export function invoke(operation: "profile_disassemble", input: string): Disassembly;

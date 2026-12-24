// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The binding protocol: its documents as they are on the wire, with names in snake_case and counters as decimal text.

import "../adaptor/native.mjs";
import { offline, respond as reply } from "../adaptor/call.mjs";
import { argumentError } from "../adaptor/errors.mjs";
import type { ObjectId, Observation } from "../adaptor/object.mjs";
import type { Release } from "../application/application.mjs";
import type { Manifest } from "../estate/estate.mjs";

/** Monitor policy as the binding protocol gives it. Only some modes have `minimum` and `monitors`. */
export type MonitorPolicyFields =
  | { mode: "inherit" | "disabled" }
  | { mode: "all_of"; monitors: string[] }
  | { mode: "at_least"; minimum: number; monitors: string[] };

/** Manifest and optional observations. A missing observation blocks the change of that object. */
export interface EstateInput {
  manifest: Manifest;
  observed?: Array<{ id: ObjectId; observation: Observation }>;
}

/** One planned change and the objects that must be ready first. */
export interface PlanStep {
  id: ObjectId;
  requires: ObjectId[];
  activation: boolean;
}

/** Plan step after comparison with the observations. `reason` explains a blocked action. */
export type PreviewStep = PlanStep & {
  action: "create" | "update" | "already_satisfied" | "blocked";
  reason: string | null;
};

/** Target and its part of the traffic in basis points. */
export interface WeightedTarget {
  target: ObjectId;
  /** 10,000 basis points equals 100 percent. */
  basis_points: number;
}

/** Ordered stages of a canary or blue/green release. */
export interface ApplicationPlan {
  application: string;
  blue_revision: string;
  green_revision: string;
  stages: Array<{
    stage: number;
    promotion: boolean;
    estate_revision: string;
    allocations: Record<string, { ingress: ObjectId; before: WeightedTarget[]; after: WeightedTarget[] }>;
    steps: PlanStep[];
  }>;
}

/** Captured profiler records, and the virtual server, iRule and event to select from them. */
export interface ReplayInput {
  virtual_path: string;
  rule: string;
  event: string;
  records: string;
  /** Records arrive newest first when true. The default is false. */
  newest_first?: boolean;
}

/** Unsigned counter as decimal text, because a JSON number can lose digits. Use `BigInt` for arithmetic. */
export type Counter = `${bigint}`;

/** One frame from the captured profiler records. The last line and time of an incomplete frame are null. */
export interface Occurrence {
  frame: "event" | "rule" | "rule_vm" | "command" | "command_vm";
  subject: string;
  parent: number | null;
  first_line: number;
  last_line: number | null;
  first_raw_time: Counter;
  last_raw_time: Counter | null;
  flow: string;
  tmm: string;
}

/** Ordered frames, opcodes, counts for each stack, and faults in the capture. */
export interface Replay {
  frames: Occurrence[];
  instructions: Array<{ opcode: string; parent: number; line: number }>;
  command_stacks: Array<{ stack: string[]; count: Counter }>;
  opcode_stacks: Array<{ stack: string[]; count: Counter }>;
  incomplete_events: number;
  malformed_lines: number[];
  unattributed_records: number;
  capture_notices: number[];
}

/** Captured Tcl bytecode with the command map that links it to its source. */
export interface BytecodeRecord {
  code_hex: string;
  source_hex: string;
  command_count: number;
  literal_hex?: string[] | null;
  command_map_hex: string;
  command_map_offsets: [number, number, number, number];
}

/** Source range of an instruction. */
export interface SourceRange {
  start_byte: number;
  end_byte: number;
  start_line: number;
  end_line: number;
}

/** Decoded instruction. The branch targets, source range and execution count can be null. */
export interface Instruction {
  pc: number;
  opcode: number;
  mnemonic: string;
  operand_hex: string;
  operands: Array<{ kind: "int1" | "int4" | "uint1" | "uint4"; value: number }>;
  literal_index: number | null;
  target_pc: number | null;
  fallthrough_pc: number | null;
  source: SourceRange | null;
  executions: Counter | null;
}

/** Instructions and control-flow graph of a captured event handler. */
export interface Disassembly {
  build: string;
  handler_source: string;
  handler_source_sha256: string;
  literal_hex: string[] | null;
  instructions: Instruction[];
  control_flow: {
    blocks: Array<{ start_pc: number; end_pc: number }>;
    edges: Array<{ from_pc: number; to_pc: number; kind: "taken" | "fallthrough" | "goto"; lane: number }>;
  };
}

/**
 * Run one operation of the binding protocol that needs no device, in this process. This is for a
 * tool that speaks the protocol, such as a bridge to another language. A program uses the classes of `bigip-control`.
 * This overload parses a tmsh monitor expression. A `BigipError` means that the library refused the operation.
 *
 * @example
 * ```ts
 * import { invoke } from "bigip-control/protocol";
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
export function invoke(operation: string, input: unknown): unknown { return offline(operation, input); }

/**
 * Answer one request of the binding protocol as it is on the wire. A refusal is a part of the reply, so this throws
 * only if `request` is not text or the module cannot run.
 * @param request JSON text of the request.
 * @returns JSON text of the reply, with `version` and `result` or `error`.
 */
export function respond(request: string): string {
  if (typeof request !== "string") throw argumentError("a request is the JSON text of an envelope");
  return reply(request);
}

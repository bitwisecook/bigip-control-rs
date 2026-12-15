// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/** Managed object kinds available to the estate planner. */
export type ObjectKind =
  | "monitor" | "pool" | "rule" | "virtual" | "profile"
  | "firewall_policy" | "waf_policy" | "dns_server_virtual" | "dns_pool" | "wide_ip";

/** Configuration fields whose schema depends on the object kind. */
export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };

/** Managed identity independent of the native REST or tmsh spelling. */
export interface ObjectId {
  authority: string;
  partition: string;
  kind: ObjectKind;
  name: string;
}

/** Managed monitor expression. Branch on mode before reading quorum or monitor paths. */
export type MonitorPolicy =
  | { mode: "inherit" | "disabled" }
  | { mode: "all_of"; monitors: string[] }
  | { mode: "at_least"; minimum: number; monitors: string[] };

/** Configuration plane and members governed by the selected writer. */
export interface Authority {
  kind: "ltm" | "dns" | "waf" | "firewall";
  writer: string;
  members: string[];
}

/** Desired object and its prerequisites. */
export interface EstateObject {
  id: ObjectId;
  desired: JsonValue;
  requires?: ObjectId[];
  borrowed?: boolean;
}

/** One site's listener and the DNS member publishing it. */
export interface Site {
  name: string;
  listener: ObjectId;
  dns_member: ObjectId;
}

/** Application topology and desired estate objects. */
export interface Manifest {
  application: string;
  revision: string;
  authorities: Record<string, Authority>;
  sites: Site[];
  publication: ObjectId;
  objects: EstateObject[];
}

/** Qualified observation supplied to the offline planner. */
export type Observation =
  | { state: "unknown" | "absent" }
  | { state: "versioned_absent"; revision: string }
  | { state: "present"; revision: string; value: JsonValue; restorable: boolean; owner?: string | null };

/** Manifest and optional externally gathered observations. */
export interface EstateInput {
  manifest: Manifest;
  observed?: Array<{ id: ObjectId; observation: Observation }>;
}

/** Listener and targets for the blue and green revisions. */
export interface Ingress {
  listener: ObjectId;
  blue: ObjectId;
  green: ObjectId;
}

/** Immediate blue/green promotion or staged green weights in basis points. */
export type Rollout = { strategy: "blue_green" } | { strategy: "canary"; stages: Array<Record<string, number>> };

/** Release topology and its desired traffic rollout. */
export interface Release {
  topology: Manifest;
  blue_revision: string;
  green_revision: string;
  ingress: Record<string, Ingress>;
  rollout: Rollout;
}

/** One planned estate change and the identities that must be ready first. */
export interface PlanStep {
  id: ObjectId;
  requires: ObjectId[];
  activation: boolean;
}

/** A plan step compared against the observed estate. The reason explains a blocked action. */
export type PreviewStep = PlanStep & {
  action: "create" | "update" | "already_satisfied" | "blocked";
  reason: string | null;
};

/** Candidate target and its share of traffic in basis points. */
export interface WeightedTarget {
  target: ObjectId;
  /** 10,000 basis points equals 100 percent. */
  basis_points: number;
}

/** Ordered canary or blue/green stages for a validated release manifest. */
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

/** Scope and captured profiler text for one offline replay. */
export interface ReplayInput {
  virtual_path: string;
  rule: string;
  event: string;
  records: string;
  /** Records arrive newest first when true. The default is false. */
  newest_first?: boolean;
}

/** Unsigned counter encoded as decimal text. Pass it to BigInt for arithmetic. */
export type Counter = `${bigint}`;

/** One frame matched in the captured profiler stream. */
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

/** Frame order, observed opcodes, per-stack counts and capture diagnostics. */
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

/** Captured Tcl bytecode and the source mapping used by disassembly. */
export interface BytecodeRecord {
  code_hex: string;
  source_hex: string;
  command_count: number;
  literal_hex?: string[] | null;
  command_map_hex: string;
  command_map_offsets: [number, number, number, number];
}

/** Source span associated with an instruction. */
export interface SourceRange {
  start_byte: number;
  end_byte: number;
  start_line: number;
  end_line: number;
}

/** Decoded opcode, operands and optional source and branch targets. */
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

/** Instruction output and basic-block graph for a captured event handler. */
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

/** Settings for launching the local bigip-control-bridge process. */
export interface Options {
  /** Absolute executable path or program on PATH. Defaults to `bigip-control-bridge`. */
  executable?: string;
  /** Milliseconds allowed for the subprocess. Defaults to 30,000. */
  timeout?: number;
}

/** An operation rejected by the versioned protocol. Transport failures use ordinary errors. */
export class BindingError extends Error {
  /** Machine-readable rejection code. Inspect the inherited message for context. */
  readonly code: string;
  constructor(code: string, message: string);
}

/**
 * Parse the native monitor expression and return its managed policy.
 *
 * @example
 * ```ts
 * const answer = invoke("monitor_policy", "/Common/tcp");
 * if (answer.mode === "all_of") console.log(answer.monitors);
 * ```
 */
export function invoke(operation: "monitor_policy", input: string, options?: Options): MonitorPolicy;
/** Compare a manifest and optional observations to produce an ordered preview. */
export function invoke(operation: "estate_preview", input: EstateInput, options?: Options): PreviewStep[];
/** Validate and plan a release without applying any stage. */
export function invoke(operation: "application_plan", input: Release, options?: Options): ApplicationPlan;
/** Replay captured profiler records for the supplied virtual, iRule, and event. */
export function invoke(operation: "profile_replay", input: ReplayInput, options?: Options): Replay;
/** Decode one captured bytecode record supplied as a JSON string. */
export function invoke(operation: "profile_disassemble", input: string, options?: Options): Disassembly;

export * from "./management.mjs";

import type { ManagementClient } from "./management.mjs";

/** Open a layered Node.js client using the installed BIG-IP bridge. */
export function createClient(options?: Options): ManagementClient;

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/** Managed object kinds that the estate planner knows. */
export type ObjectKind =
  | "monitor" | "pool" | "rule" | "virtual" | "profile"
  | "firewall_policy" | "waf_policy" | "dns_server_virtual" | "dns_pool" | "wide_ip";

/** JSON value for fields that have a different schema for each object kind. */
export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };

/** Managed identity. It is the same for REST and tmsh, which spell paths differently. */
export interface ObjectId {
  authority: string;
  partition: string;
  kind: ObjectKind;
  name: string;
}

/** Monitor policy. Test `mode` first, because only some modes have `minimum` and `monitors`. */
export type MonitorPolicy =
  | { mode: "inherit" | "disabled" }
  | { mode: "all_of"; monitors: string[] }
  | { mode: "at_least"; minimum: number; monitors: string[] };

/** Authority with its kind, its writer and the members that the writer controls. */
export interface Authority {
  kind: "ltm" | "dns" | "waf" | "firewall";
  writer: string;
  members: string[];
}

/** Desired object and the objects that it depends on. A borrowed object belongs to another owner. */
export interface EstateObject {
  id: ObjectId;
  desired: JsonValue;
  requires?: ObjectId[];
  borrowed?: boolean;
}

/** Listener of one site and the DNS member that publishes it. */
export interface ServingPath {
  name: string;
  listener: ObjectId;
  dns_member: ObjectId;
}

/** Application topology and the desired objects of the estate. */
export interface Manifest {
  application: string;
  revision: string;
  authorities: Record<string, Authority>;
  sites: ServingPath[];
  publication: ObjectId;
  objects: EstateObject[];
}

/** State of one object. `revision` identifies the observed version. */
export type Observation =
  | { state: "unknown" | "absent" }
  | { state: "versioned_absent"; revision: string }
  | { state: "present"; revision: string; value: JsonValue; restorable: boolean; owner?: string | null };

/** Manifest and optional observations. A missing observation blocks the change of that object. */
export interface EstateInput {
  manifest: Manifest;
  observed?: Array<{ id: ObjectId; observation: Observation }>;
}

/** Listener with its blue and green targets. */
export interface Ingress {
  listener: ObjectId;
  blue: ObjectId;
  green: ObjectId;
}

/** Blue/green promotion in one stage, or canary stages. A stage maps each ingress to its green weight in basis points. */
export type Rollout = { strategy: "blue_green" } | { strategy: "canary"; stages: Array<Record<string, number>> };

/** Application topology, its two revisions and the rollout between them. */
export interface Release {
  topology: Manifest;
  blue_revision: string;
  green_revision: string;
  ingress: Record<string, Ingress>;
  rollout: Rollout;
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

/** Settings for the local bigip-control-bridge process. */
export interface Options {
  /** Absolute executable path or program on PATH. Defaults to `bigip-control-bridge`. */
  executable?: string;
  /** Milliseconds allowed for the process. By default there is no limit. */
  timeout?: number;
}

/** The library rejected an operation. A process or JSON failure is an ordinary Error. */
export class BindingError extends Error {
  /** Machine-readable rejection code. Inspect the inherited message for context. */
  readonly code: string;
  /** Fields of the error, or null. Only the operations on declared applications give them. */
  readonly detail: DeclaredFailure | null;
  constructor(code: string, message: string, detail?: DeclaredFailure | null, options?: { cause?: unknown });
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

export * from "./management.mjs";

import type { DeclaredFailure, ManagementClient, SecretLookup, SecretResolver, SecretSource } from "./management.mjs";

/** One iControl REST request for a `CustomRestDriver`. `console.log` does not show its body. */
export class RestRequest {
  private constructor();
  readonly method: string;
  /** Path and query, without the host. */
  readonly target: string;
  /** Headers, without credentials. */
  readonly headers: Readonly<Record<string, string>>;
  /**
   * Body, or null for a read. It can contain the value of a secret, so do not log it. The library overwrites this
   * array after the driver gives its answer. It is a `Uint8Array` that `fetch` accepts as a body.
   */
  readonly body: ReturnType<typeof Uint8Array.of> | null;
}

/** Answer of the device, for each status. A `Response` from `fetch` is also an answer. */
export interface RestAnswer {
  readonly status: number;
  /**
   * A record can have an array for a header that occurs more than one time, as `headers` of `http.IncomingMessage`
   * does.
   */
  readonly headers?: Iterable<readonly [string, string]> | Readonly<Record<string, string | readonly string[] | undefined>>;
  readonly body?: string | Uint8Array | ArrayBuffer | null;
}

/** Sends one request. It adds the credentials and sends the request one time. Use a time limit for each request. */
export type RestSender = (request: RestRequest) => Response | RestAnswer | Promise<Response | RestAnswer>;

/**
 * A driver that you write, with your own HTTP client. The library makes each `RestRequest`, and decodes and checks
 * each answer. The library operates in this process, and not in a bridge process.
 *
 * Each read of an `Adaptor` with this driver gives a Promise, because your function can be `async`. If your function
 * fails, the result is not known. Its error is `cause` of the `BindingError` or the `SecretError`, and its text is not
 * in their message.
 *
 * An `Estate` and `Adaptor.applyDeclared` need a driver of the library.
 *
 * @example
 * ```ts
 * const driver = new CustomRestDriver(({ method, target, headers, body }) => fetch(new URL(target, origin), {
 *   method, body, headers: { ...headers, authorization }, redirect: "manual", signal: AbortSignal.timeout(30_000),
 * }), { secrets: new EnvSecretResolver(), verifiesTls: true });
 * const adaptor = createClient().adaptor({ authority: "east", driver });
 * const members = await adaptor.pool("/Common/web").members;
 * ```
 */
export class CustomRestDriver {
  #private;
  /**
   * @param send Function that sends one request.
   * @param options `secrets` is the resolver for `Adaptor.writeSecret`. Give `verifiesTls: true` if `send` verifies the
   * certificate of the appliance. The library sends a secret only through a driver that does, because another host could
   * read it.
   * @throws `Error` if the package has no native module for this platform.
   */
  constructor(send: RestSender, options?: { secrets?: SecretSource | null; verifiesTls?: boolean });
  /** Resolver that gets the value of a token. `console.log` does not show it. */
  readonly secrets: SecretSource | null;
  /** True if the function verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls: boolean;
}

/**
 * Gets secrets from the environment variables of the program. The secret `checkout-probe` is in `CHECKOUT_PROBE`,
 * and `kv/shop/api#key` is in `KV_SHOP_API_KEY`.
 */
export class EnvSecretResolver implements SecretResolver {
  /**
   * @param prefix Text in front of each name, such as `SHOP_`. Use one if a person that you do not trust can write
   * the tokens.
   */
  constructor(prefix?: string);
  readonly prefix: string;
  resolve(lookup: SecretLookup): string | undefined;
}

/**
 * Gets secrets from a `.env` file. The names are the same as for `EnvSecretResolver`. This reads the file for each
 * secret. Make sure that only your account can read it.
 *
 * A line is `NAME=value`, also after `export`. A `#` starts a comment at the start of a line or after a space. Text
 * in `'` is used as it is. Text in `"` can have `\n`, `\r`, `\t`, `\"`, `\\` and `\$`. A `$` has no special
 * meaning, and a value is always on one line. The last line with a name wins.
 */
export class DotEnvSecretResolver implements SecretResolver {
  /**
   * @param path Path of the file. The default is `.env` in the current directory.
   * @param prefix Text in front of each name, as for `EnvSecretResolver`.
   */
  constructor(path?: string | URL, prefix?: string);
  readonly path: string | URL;
  readonly prefix: string;
  resolve(lookup: SecretLookup): Promise<string | null>;
}

/**
 * Gets secrets from a file with one `name=value` on each line. The name is the exact text of the token, such as
 * `checkout-probe` or `kv/shop/api#key`. This reads the file for each secret. Make sure that only your account can
 * read it.
 *
 * The value is all the text after the first `=`, without the spaces at its start and end. Quotes have no special
 * meaning. An empty line and a line that starts with `#` have no effect. The last line with a name wins.
 */
export class KeyValueSecretResolver implements SecretResolver {
  constructor(path: string | URL);
  readonly path: string | URL;
  resolve(lookup: SecretLookup): Promise<string | null>;
}

/**
 * Gets secrets from the arguments of the program. The argument is `--secret NAME=VALUE` or `--secret=NAME=VALUE`,
 * and the name is the exact text of the token. The last argument with a name wins, and `--` ends the arguments that
 * this reads.
 *
 * Other users of the computer can see the arguments of a program, and a shell can keep them in its history. Use this
 * for a test, and a file or a store for other work.
 */
export class ArgumentSecretResolver implements SecretResolver {
  /**
   * @param args Arguments. The default is the arguments of this program.
   * @throws `TypeError` if an argument after `--secret` is not correct.
   */
  constructor(args?: Iterable<string>);
  resolve(lookup: SecretLookup): string | undefined;
}

/** Create a Node.js client that uses the installed bigip-control-bridge. The options apply to each request. */
export function createClient(options?: Options): ManagementClient;

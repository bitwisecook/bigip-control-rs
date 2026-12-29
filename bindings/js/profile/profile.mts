// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The profiles of an iRule: counters, connections, captured records and bytecode.

import { offline } from "../adaptor/call.mjs";
import { rangeError } from "../adaptor/errors.mjs";
import { frozen, made, neededOf, onlyLibrary, optionsOf } from "../internal.mjs";
import type { Disassembly, Replay } from "../protocol/index.mjs";

const hex = (bytes: Uint8Array): string => Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");

/** A counter as the library writes it: decimal text, so that no digit is lost. */
type Count = string | number | null;

const optionalCounter = (value: Count): bigint | null => (value === null ? null : BigInt(value));

/** Counters and CPU cycles for one event and priority. A null counter was not in the response. */
export interface EventTiming {
  event: string;
  priority: bigint | null;
  executions: bigint | null;
  failures: bigint | null;
  aborts: bigint | null;
  minCycles: bigint | null;
  avgCycles: bigint | null;
  maxCycles: bigint | null;
}

interface RawTiming {
  readonly path: string;
  readonly generation: Count;
  readonly events: readonly {
    readonly event: string; readonly priority: Count; readonly executions: Count; readonly failures: Count;
    readonly aborts: Count; readonly min_cycles: Count; readonly avg_cycles: Count; readonly max_cycles: Count;
  }[];
  readonly warning: string | null;
}

let timingOf: (raw: RawTiming) => RuleTiming;

/** Counters from a rule stats response. */
export class RuleTiming {
  /** Qualified rule path. */
  readonly path: string;
  /** Configuration generation. */
  readonly generation: bigint | null;
  /** Event timing rows. */
  readonly events: readonly EventTiming[];
  /** Warning from the device. */
  readonly warning: string | null;

  /** Decode a saved rule stats response. Give the original text, because `JSON.parse` loses digits of large counters. */
  static parse(rule: string, document: string): RuleTiming {
    return new RuleTiming(made, offline("profile_timing_decode", { rule, document }));
  }

  static { timingOf = raw => new RuleTiming(made, raw); }

  private constructor(token: typeof made, { path, generation, events, warning }: RawTiming) {
    onlyLibrary(token, "use RuleTiming.parse(rule, document)");
    this.path = path;
    this.generation = optionalCounter(generation);
    this.events = frozen(events.map(row => ({
      event: row.event,
      priority: optionalCounter(row.priority),
      executions: optionalCounter(row.executions),
      failures: optionalCounter(row.failures),
      aborts: optionalCounter(row.aborts),
      minCycles: optionalCounter(row.min_cycles),
      avgCycles: optionalCounter(row.avg_cycles),
      maxCycles: optionalCounter(row.max_cycles),
    })));
    this.warning = warning;
    Object.freeze(this);
  }
}

/** Identity of the local device, which is the same before and after the read. */
export interface DeviceIdentity {
  member: string;
  version: string;
  build: string;
}

/** Device identity and event counters from one read. */
export interface TimingSample {
  device: DeviceIdentity;
  timing: RuleTiming;
}

export const timingSampleOf = ({ device, timing }: { device: DeviceIdentity; timing: RawTiming }): TimingSample =>
  frozen({ device, timing: timingOf(timing) });

/** IP address with an optional route domain and port. */
export interface ConnectionEndpoint {
  readonly ip: string;
  readonly routeDomain: number | null;
  readonly port: number | null;
}

/** Counters for one leg. The device is the receiver of `bytesReceived` and the sender of `bytesSent`. */
export interface LegCounters {
  readonly bytesReceived: bigint | null;
  readonly bytesSent: bigint | null;
  readonly packetsReceived: bigint | null;
  readonly packetsSent: bigint | null;
}

/** One connection with its client leg and origin leg. `appliance` is the source address of the device. */
export interface ConnectionRow {
  readonly client: ConnectionEndpoint;
  readonly listener: ConnectionEndpoint;
  readonly appliance: ConnectionEndpoint | null;
  readonly origin: ConnectionEndpoint | null;
  readonly clientLeg: LegCounters;
  readonly originLeg: LegCounters;
  readonly ipProtocol: number | null;
  readonly idleSeconds: bigint | null;
  readonly slot: string | null;
  readonly tmm: bigint | null;
}

/** Connections to a listener port. */
export interface ConnectionTable {
  readonly listenerPort: number;
  readonly connections: readonly ConnectionRow[];
  readonly warning: string | null;
}

/** Connection table and device identity from one read. */
export interface ConnectionSample {
  readonly device: Readonly<DeviceIdentity>;
  readonly table: ConnectionTable;
}

/** The endpoint role on the connection's client or origin leg. */
export type ConnectionEnd = "client" | "listener" | "translatedSource" | "origin";

/** Match an IP address with an optional route domain, a positive port, or both. */
export type EndpointMatch =
  | { readonly ip: string; readonly routeDomain?: number; readonly port?: number }
  | { readonly ip?: never; readonly routeDomain?: never; readonly port: number };

/** A conjunction of endpoint selectors and a positive row budget. */
export interface ConnectionLookup {
  readonly endpoints: Readonly<Partial<Record<ConnectionEnd, EndpointMatch>>>;
  readonly maxRows: number;
}

/** Host read-start time, retained to nanosecond precision. */
export interface ConnectionReadTime {
  readonly secondsSinceEpoch: number;
  readonly nanoseconds: number;
}

/** A scoped connection-table observation from a physical member. */
export interface ConnectionLookupSample {
  readonly device: Readonly<DeviceIdentity>;
  readonly query: ConnectionLookup;
  readonly readStartedAt: ConnectionReadTime;
  readonly connections: readonly ConnectionRow[];
  readonly warning: string | null;
}

type WireEnd = "client" | "listener" | "translated_source" | "origin";

type WireMatch =
  | { readonly type: "port"; readonly port: number }
  | { readonly type: "address"; readonly ip: string; readonly route_domain?: number | null }
  | { readonly type: "socket"; readonly ip: string; readonly route_domain?: number | null; readonly port: number };

interface WireLookup {
  readonly endpoints: Readonly<Partial<Record<WireEnd, WireMatch>>>;
  readonly max_rows: number;
}

const connectionEnds = ["client", "listener", "translatedSource", "origin"] as const;

/** @internal */
export function lookupInput(query: ConnectionLookup): WireLookup {
  const { endpoints, maxRows } = neededOf(query, ["endpoints", "maxRows"]);
  if (!Number.isSafeInteger(maxRows) || maxRows <= 0) throw rangeError("maxRows must be a positive safe integer");
  const supplied = optionsOf(endpoints, connectionEnds);
  const selectors: Partial<Record<WireEnd, WireMatch>> = {};
  for (const role of connectionEnds) {
    if (!Object.hasOwn(supplied, role)) continue;
    const { ip, routeDomain, port } = optionsOf(supplied[role], ["ip", "routeDomain", "port"]);
    if (port !== undefined && (!Number.isInteger(port) || port < 1 || port > 65_535)) {
      throw rangeError("a connection selector port must be an integer from 1 to 65535");
    }
    if (routeDomain !== undefined && (!Number.isInteger(routeDomain) || routeDomain < 0 || routeDomain > 0xffff_ffff)) {
      throw rangeError("routeDomain must be an unsigned 32-bit integer");
    }
    const key = role === "translatedSource" ? "translated_source" : role;
    if (ip === undefined) {
      if (port === undefined || routeDomain !== undefined) {
        throw rangeError("select an IP address or port and use a route domain only with an IP address");
      }
      selectors[key] = { type: "port", port };
    } else {
      if (typeof ip !== "string" || ip.length === 0) throw rangeError("ip must be a numeric IP address");
      const address = routeDomain === undefined ? { ip } : { ip, route_domain: routeDomain };
      selectors[key] = port === undefined ? { type: "address", ...address } : { type: "socket", ...address, port };
    }
  }
  if (Object.keys(selectors).length === 0) throw rangeError("a connection lookup needs at least one selector");
  return { endpoints: selectors, max_rows: maxRows };
}

interface RawEndpoint { readonly ip: string; readonly route_domain: number | null; readonly port: number | null }

interface RawLeg {
  readonly bytes_received: Count; readonly bytes_sent: Count;
  readonly packets_received: Count; readonly packets_sent: Count;
}

interface RawRow {
  readonly client: RawEndpoint; readonly listener: RawEndpoint;
  readonly appliance: RawEndpoint | null; readonly origin: RawEndpoint | null;
  readonly client_leg: RawLeg; readonly origin_leg: RawLeg;
  readonly ip_protocol: number | null; readonly idle_seconds: Count; readonly slot: string | null; readonly tmm: Count;
}

interface RawTable {
  readonly query: { readonly listener_port: number };
  readonly connections: readonly RawRow[];
  readonly warning: string | null;
}

interface RawLookupSample {
  readonly device: DeviceIdentity;
  readonly query: WireLookup;
  readonly read_started_at: { readonly secs_since_epoch: number; readonly nanos_since_epoch: number };
  readonly connections: readonly RawRow[];
  readonly warning: string | null;
}

const endpoint = (value: RawEndpoint): ConnectionEndpoint =>
  ({ ip: value.ip, routeDomain: value.route_domain, port: value.port });

const legCounters = (value: RawLeg): LegCounters => ({
  bytesReceived: optionalCounter(value.bytes_received), bytesSent: optionalCounter(value.bytes_sent),
  packetsReceived: optionalCounter(value.packets_received), packetsSent: optionalCounter(value.packets_sent),
});

const connectionRow = (row: RawRow): ConnectionRow => ({
  client: endpoint(row.client), listener: endpoint(row.listener),
  appliance: row.appliance === null ? null : endpoint(row.appliance),
  origin: row.origin === null ? null : endpoint(row.origin),
  clientLeg: legCounters(row.client_leg), originLeg: legCounters(row.origin_leg),
  ipProtocol: row.ip_protocol, idleSeconds: optionalCounter(row.idle_seconds),
  slot: row.slot, tmm: optionalCounter(row.tmm),
});

export const connectionSampleOf = (
  { device, table }: { device: DeviceIdentity; table: RawTable },
): ConnectionSample => frozen({
  device,
  table: {
    listenerPort: table.query.listener_port,
    connections: table.connections.map(connectionRow),
    warning: table.warning,
  },
});

const endpointMatch = (match: WireMatch): EndpointMatch => {
  if (match.type === "port") return { port: match.port };
  const address = match.route_domain == null ? { ip: match.ip } : { ip: match.ip, routeDomain: match.route_domain };
  return match.type === "address" ? address : { ...address, port: match.port };
};

/** @internal */
export const connectionLookupOf = (raw: RawLookupSample): ConnectionLookupSample => frozen({
  device: raw.device,
  query: {
    endpoints: Object.fromEntries(Object.entries(raw.query.endpoints).map(([role, match]) => [
      role === "translated_source" ? "translatedSource" : role, endpointMatch(match),
    ])),
    maxRows: raw.query.max_rows,
  },
  readStartedAt: {
    secondsSinceEpoch: raw.read_started_at.secs_since_epoch,
    nanoseconds: raw.read_started_at.nanos_since_epoch,
  },
  connections: raw.connections.map(connectionRow),
  warning: raw.warning,
});

/** Captured profiler records, and the virtual server, iRule and event to select from them. */
export interface Capture {
  virtualPath: string;
  rule: string;
  event: string;
  records: string;
  newestFirst?: boolean;
}

/** Replay report. Counters and raw times are bigint, so that no digits are lost. */
export interface ReplayReport {
  frames: Array<{
    frame: string; subject: string; parent: number | null; firstLine: number; lastLine: number | null;
    flow: string; tmm: string; firstRawTime: bigint; lastRawTime: bigint | null;
  }>;
  instructions: Array<{ opcode: string; parent: number; line: number }>;
  commandStacks: Array<{ stack: string[]; count: bigint }>;
  opcodeStacks: Array<{ stack: string[]; count: bigint }>;
  malformedLines: number[];
  incompleteEvents: number;
  unattributedRecords: number;
  captureNotices: number[];
}

/** Captured bytecode and its command map as byte arrays. */
export interface Bytecode {
  code: Uint8Array;
  source: Uint8Array;
  commandCount: number;
  commandMap: Uint8Array;
  commandMapOffsets: [number, number, number, number];
  literals?: Uint8Array[];
}

/** Decoded instruction. The branch targets, source range and execution count can be null. */
export interface NativeInstruction {
  pc: number;
  opcode: number;
  mnemonic: string;
  operandHex: string;
  operands: Array<{ kind: "int1" | "int4" | "uint1" | "uint4"; value: number }>;
  literalIndex: number | null;
  targetPC: number | null;
  fallthroughPC: number | null;
  executions: bigint | null;
  source: { startByte: number; endByte: number; startLine: number; endLine: number } | null;
}

let decodedOf: (data: Disassembly) => DecodedBytecode;

/** Decoded bytecode with lookup by address and by branch target. */
export class DecodedBytecode {
  readonly #byPC: ReadonlyMap<number, NativeInstruction>;
  readonly build: string;
  readonly source: string;
  readonly sourceDigest: string;
  readonly literalHex: string[] | null;
  readonly instructions: NativeInstruction[];
  readonly controlFlow: {
    blocks: Array<{ startPC: number; endPC: number }>;
    edges: Array<{ fromPC: number; toPC: number; kind: string; lane: number }>;
  };

  static { decodedOf = data => new DecodedBytecode(made, data); }

  private constructor(token: typeof made, data: Disassembly) {
    onlyLibrary(token, "use disassemble(bytecode)");
    this.build = data.build;
    this.source = data.handler_source;
    this.sourceDigest = data.handler_source_sha256;
    this.literalHex = data.literal_hex;
    this.instructions = data.instructions.map(row => ({
      pc: row.pc, opcode: row.opcode, mnemonic: row.mnemonic, operandHex: row.operand_hex,
      operands: row.operands, literalIndex: row.literal_index, targetPC: row.target_pc,
      fallthroughPC: row.fallthrough_pc, executions: optionalCounter(row.executions),
      source: row.source === null ? null : {
        startByte: row.source.start_byte, endByte: row.source.end_byte,
        startLine: row.source.start_line, endLine: row.source.end_line,
      },
    }));
    this.controlFlow = {
      blocks: data.control_flow.blocks.map(({ start_pc, end_pc }) => ({ startPC: start_pc, endPC: end_pc })),
      edges: data.control_flow.edges.map(({ from_pc, to_pc, kind, lane }) => ({ fromPC: from_pc, toPC: to_pc, kind, lane })),
    };
    this.#byPC = new Map(this.instructions.map(instruction => [instruction.pc, instruction]));
  }

  /** The instruction at an address, or null. */
  instructionAt(pc: number): NativeInstruction | null { return this.#byPC.get(pc) ?? null; }
  /** The instruction that a branch goes to, or null. */
  target(instruction: NativeInstruction): NativeInstruction | null {
    return instruction.targetPC === null ? null : this.instructionAt(instruction.targetPC);
  }
}

/** Replay captured profiler records. No I/O. Counters and raw times are bigint, so that no digits are lost. */
export function replay(capture: Capture): ReplayReport {
  const report = offline<Replay>("profile_replay", {
    virtual_path: capture.virtualPath, rule: capture.rule, event: capture.event,
    records: capture.records, newest_first: capture.newestFirst,
  });
  const stackCounts = (rows: Replay["command_stacks"]) =>
    rows.map(({ stack, count }) => ({ stack, count: BigInt(count) }));
  return {
    frames: report.frames.map(row => ({
      frame: row.frame, subject: row.subject, parent: row.parent, firstLine: row.first_line,
      lastLine: row.last_line, flow: row.flow, tmm: row.tmm,
      firstRawTime: BigInt(row.first_raw_time), lastRawTime: optionalCounter(row.last_raw_time),
    })),
    instructions: report.instructions,
    commandStacks: stackCounts(report.command_stacks),
    opcodeStacks: stackCounts(report.opcode_stacks),
    malformedLines: report.malformed_lines, incompleteEvents: report.incomplete_events,
    unattributedRecords: report.unattributed_records, captureNotices: report.capture_notices,
  };
}

/** Decode bytecode, and link instructions to source ranges and branch targets. No I/O. */
export function disassemble(bytecode: Bytecode): DecodedBytecode {
  return decodedOf(offline("profile_disassemble", {
    code_hex: hex(bytecode.code), source_hex: hex(bytecode.source),
    command_count: bytecode.commandCount, command_map_hex: hex(bytecode.commandMap),
    command_map_offsets: bytecode.commandMapOffsets, literal_hex: bytecode.literals?.map(hex),
  }));
}

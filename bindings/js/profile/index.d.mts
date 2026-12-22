// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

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

/** Counters from a rule stats response. */
export class RuleTiming {
  private constructor();
  /** Decode a saved rule stats response. Give the original text, because `JSON.parse` loses digits of large counters. */
  static parse(rule: string, document: string): RuleTiming;
  path: string;
  generation: bigint | null;
  events: EventTiming[];
  warning: string | null;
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
  operands: Array<{ kind: Instruction["operands"][number]["kind"]; value: number }>;
  literalIndex: number | null;
  targetPC: number | null;
  fallthroughPC: number | null;
  executions: bigint | null;
  source: { startByte: number; endByte: number; startLine: number; endLine: number } | null;
}

/** Decoded bytecode with lookup by address and by branch target. */
export class DecodedBytecode {
  readonly build: string;
  readonly source: string;
  readonly sourceDigest: string;
  readonly literalHex: string[] | null;
  readonly instructions: NativeInstruction[];
  readonly controlFlow: {
    blocks: Array<{ startPC: number; endPC: number }>;
    edges: Array<{ fromPC: number; toPC: number; kind: string; lane: number }>;
  };
  instructionAt(pc: number): NativeInstruction | null;
  target(instruction: NativeInstruction): NativeInstruction | null;
}

/** Replay captured profiler records. No I/O. */
export function replay(capture: Capture): ReplayReport;

/** Decode bytecode, and link instructions to source ranges and branch targets. No I/O. */
export function disassemble(bytecode: Bytecode): DecodedBytecode;

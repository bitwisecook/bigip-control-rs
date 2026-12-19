// SPDX-License-Identifier: MIT

// The profiler. The package exports it through profile/index.mjs.

export function hex(bytes) {
  return Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");
}

/**
 * Counters for one event and priority. A null counter was not in the response.
 * @typedef {object} EventTiming
 * @property {string} event Event name.
 * @property {bigint|null} priority Handler priority.
 * @property {bigint|null} executions Number of executions.
 * @property {bigint|null} failures Number of failures.
 * @property {bigint|null} aborts Number of aborts.
 * @property {bigint|null} minCycles Reported minimum CPU cycles.
 * @property {bigint|null} avgCycles Reported average CPU cycles.
 * @property {bigint|null} maxCycles Reported maximum CPU cycles.
 */

/**
 * Counters from a rule stats response.
 * @typedef {object} RuleTiming
 * @property {string} path Qualified rule path.
 * @property {bigint|null} generation Configuration generation.
 * @property {EventTiming[]} events Event timing rows.
 * @property {string|null} warning Warning from the device.
 */

/**
 * Identity of the local device, which is the same before and after the read.
 * @typedef {object} DeviceIdentity
 * @property {string} member Local member identity.
 * @property {string} version Software version of the device.
 * @property {string} build Software build of the device.
 */

/**
 * Device identity and event counters from one read.
 * @typedef {object} TimingSample
 * @property {DeviceIdentity} device Device identity.
 * @property {RuleTiming} timing Event counters.
 */

function optionalCounter(value) {
  return value === null ? null : BigInt(value);
}

export function ruleTiming(timing) {
  return {
    path: timing.path,
    generation: optionalCounter(timing.generation),
    events: timing.events.map(row => ({
      event: row.event,
      priority: optionalCounter(row.priority),
      executions: optionalCounter(row.executions),
      failures: optionalCounter(row.failures),
      aborts: optionalCounter(row.aborts),
      minCycles: optionalCounter(row.min_cycles),
      avgCycles: optionalCounter(row.avg_cycles),
      maxCycles: optionalCounter(row.max_cycles),
    })),
    warning: timing.warning,
  };
}

/**
 * IP address with an optional route domain and port.
 * @typedef {object} ConnectionEndpoint
 * @property {string} ip Canonical IPv4 or IPv6 address.
 * @property {number|null} routeDomain BIG-IP route domain.
 * @property {number|null} port TCP or UDP port.
 */

/**
 * Counters for one leg. The device is the receiver of `bytesReceived` and the sender of `bytesSent`.
 * @typedef {object} LegCounters
 * @property {bigint|null} bytesReceived Bytes into the device.
 * @property {bigint|null} bytesSent Bytes out of the device.
 * @property {bigint|null} packetsReceived Packets into the device.
 * @property {bigint|null} packetsSent Packets out of the device.
 */

/**
 * One connection with its client leg and origin leg.
 * @typedef {object} ConnectionRow
 * @property {ConnectionEndpoint} client Client address.
 * @property {ConnectionEndpoint} listener Listener address on the client leg.
 * @property {ConnectionEndpoint|null} appliance Source address of the device on the origin leg.
 * @property {ConnectionEndpoint|null} origin Server address on the origin leg.
 * @property {LegCounters} clientLeg Counters between the client and the device.
 * @property {LegCounters} originLeg Counters between the device and the server.
 * @property {number|null} ipProtocol IP protocol number.
 * @property {bigint|null} idleSeconds Idle time in seconds.
 * @property {string|null} slot Slot of the device.
 * @property {bigint|null} tmm Index of the Traffic Management Microkernel (TMM).
 */

/**
 * Connections to a listener port.
 * @typedef {object} ConnectionTable
 * @property {number} listenerPort Requested listener port.
 * @property {ReadonlyArray<ConnectionRow>} connections One row for each connection.
 * @property {string|null} warning Warning from the device.
 */

/**
 * Connection table and device identity from one read.
 * @typedef {object} ConnectionSample
 * @property {DeviceIdentity} device Device identity.
 * @property {ConnectionTable} table Connection table.
 */

function connectionEndpoint(value) {
  return value === null ? null : Object.freeze({ ip: value.ip, routeDomain: value.route_domain, port: value.port });
}

function legCounters(value) {
  return Object.freeze({
    bytesReceived: optionalCounter(value.bytes_received), bytesSent: optionalCounter(value.bytes_sent),
    packetsReceived: optionalCounter(value.packets_received), packetsSent: optionalCounter(value.packets_sent),
  });
}

export function connectionTable(table) {
  return Object.freeze({
    listenerPort: table.query.listener_port,
    connections: Object.freeze(table.connections.map(row => Object.freeze({
      client: connectionEndpoint(row.client), listener: connectionEndpoint(row.listener),
      appliance: connectionEndpoint(row.appliance), origin: connectionEndpoint(row.origin),
      clientLeg: legCounters(row.client_leg), originLeg: legCounters(row.origin_leg),
      ipProtocol: row.ip_protocol, idleSeconds: optionalCounter(row.idle_seconds),
      slot: row.slot, tmm: optionalCounter(row.tmm),
    }))),
    warning: table.warning,
  });
}

/** Decoded bytecode with lookup by address and by branch target. */
export class DecodedBytecode {
  constructor(data) {
    this.build = data.build;
    this.source = data.handler_source;
    this.sourceDigest = data.handler_source_sha256;
    this.literalHex = data.literal_hex;
    this.instructions = data.instructions.map(row => ({
      pc: row.pc, opcode: row.opcode, mnemonic: row.mnemonic, operandHex: row.operand_hex,
      operands: row.operands, literalIndex: row.literal_index, targetPC: row.target_pc,
      fallthroughPC: row.fallthrough_pc, executions: row.executions === null ? null : BigInt(row.executions),
      source: row.source === null ? null : {
        startByte: row.source.start_byte, endByte: row.source.end_byte,
        startLine: row.source.start_line, endLine: row.source.end_line,
      },
    }));
    this.controlFlow = {
      blocks: data.control_flow.blocks.map(({ start_pc, end_pc }) => ({ startPC: start_pc, endPC: end_pc })),
      edges: data.control_flow.edges.map(({ from_pc, to_pc, kind, lane }) => ({ fromPC: from_pc, toPC: to_pc, kind, lane })),
    };
    this._byPC = new Map(this.instructions.map(instruction => [instruction.pc, instruction]));
  }

  instructionAt(pc) { return this._byPC.get(pc) ?? null; }
  target(instruction) { return instruction.targetPC === null ? null : this.instructionAt(instruction.targetPC); }
}

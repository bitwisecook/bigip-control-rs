// SPDX-License-Identifier: MIT

import type {
  Authority, Ingress, Instruction, JsonValue, Manifest, ObjectId, ObjectKind, Observation, PlanStep, PreviewStep, Release, Rollout,
} from "./index.mjs";

/** A projection the selected driver could not qualify. */
export class ProjectionError extends Error {
  constructor(id: ObjectId, property: string, state: Observation["state"]);
  readonly id: ObjectId;
  readonly property: string;
  readonly state: Observation["state"];
}

/** Absolute administrative path for a BIG-IP folder. */
export class Folder {
  constructor(path: string);
  readonly path: string;
  readonly partition: string;
  readonly segments: readonly string[];
  readonly parent: Folder | null;
  toString(): string;
}

/** Absolute path of one configured object. */
export class ObjectPath {
  constructor(path: string);
  readonly path: string;
  readonly name: string;
  readonly folder: Folder;
  readonly partition: string;
  resolve(reference: string | ObjectPath): ObjectPath;
  toString(): string;
}

/** Parsed BIG-IP IP or DNS destination. */
export class Endpoint {
  private constructor();
  readonly source: string;
  readonly address: string;
  readonly family: 4 | 6 | null;
  readonly folder: Folder | null;
  readonly partition: string | null;
  readonly routeDomain: number | null;
  readonly port: number | null;
  readonly portSpelling: string | null;
  readonly ip: string | null;
  readonly hostname: string | null;
  toString(): string;
  toJSON(): string;
}

/** Archive formats available to the configuration adaptor. */
export type ArchiveFormat = "scf" | "ucs" | "qkview";

/** Read-only snapshot driver settings. */
export class ArchiveDriver {
  constructor(path: string, options?: { format?: ArchiveFormat; passphrase?: string });
}

/** Direct management connection settings. */
export interface RestOptions {
  host: string;
  username: string;
  password: string;
  port?: number;
  verifyTLS?: boolean;
  timeoutSeconds?: number;
}

/** Direct iControl REST driver settings. */
export class RestDriver {
  constructor(options: RestOptions);
}

/** Settings for a tmsh carrier. */
export class TmshDriver {
  private constructor();
  static overSSH(options: Pick<RestOptions, "host" | "username" | "password" | "port"> & { knownHosts: string }): TmshDriver;
  /** Use a REST connection for managed read-only tmsh commands. */
  static overREST(driver: RestDriver): TmshDriver;
}

/** Drivers that support the shared read adaptor. */
export type Driver = ArchiveDriver | RestDriver | TmshDriver;

/** Driver observation with writer identity and revised values. */
export interface Projection {
  writer: string | null;
  observation: Observation;
}

/** A managed reference with its originating property. */
export class ObjectLink<T extends ManagedObject> {
  constructor(parent: ManagedObject, property: string, target: T);
  readonly parent: ManagedObject;
  readonly property: string;
  readonly target: T;
}

/** An object bound to the adaptor that owns its authority. */
export class ManagedObject {
  readonly id: ObjectId;
  readonly path: ObjectPath;
  readonly folder: Folder;
  readonly partition: string;
  observe(...fields: string[]): Projection;
}

/** Bound LTM virtual server. */
export class VirtualServer extends ManagedObject {
  readonly destination: Endpoint;
  readonly pool: Pool | null;
  readonly poolLink: ObjectLink<Pool> | null;
  readonly rules: Rule[];
  /** Read the listener, optional pool and ordered iRules with one revision. */
  readConfiguration(): VirtualReadback;
}

/** Listener and linked objects from one managed observation. */
export class VirtualReadback {
  private constructor();
  readonly revision: string;
  readonly destination: Endpoint;
  readonly pool: Pool | null;
  readonly rules: readonly Rule[];
}

/** A named pool member whose endpoint may be unavailable. */
export class PoolMember {
  readonly parent: Pool;
  readonly property: "members";
  readonly name: string;
  readonly endpoint: Endpoint | null;
}

/** A managed monitor expression with its configured paths. */
export interface NativeMonitorPolicy {
  mode: "inherit" | "disabled" | "all_of" | "at_least";
  minimum: number | null;
  monitors: ObjectPath[];
}

/** Configured members and monitor policy from one read-only observation. */
export class PoolReadback {
  private constructor();
  readonly revision: string;
  readonly members: readonly PoolMember[];
  readonly monitorPolicy: NativeMonitorPolicy;
}

/** Bound LTM pool. */
export class Pool extends ManagedObject {
  /** Configured members. A REST read throws if the collection pages cannot be verified. */
  readonly members: PoolMember[];
  /** Read members and monitor policy together. An unavailable observation throws. */
  readConfiguration(): PoolReadback;
  /** Endpoint-shaped member names as written in the configuration. */
  readonly configuredEndpoints: Endpoint[];
  readonly destinations: Endpoint[];
  readonly monitorPolicy: NativeMonitorPolicy;
  readonly monitors: Monitor[];
}

/** Bound iRule. */
export class Rule extends ManagedObject {
  readonly source: string;
  /** Read timing counters and verify the bound iControl REST device. */
  sampleTiming(): TimingSample;
}

/** Configured probe timing in seconds and the observation revision. */
export class MonitorTiming {
  private constructor();
  readonly revision: string;
  readonly interval: number;
  readonly timeout: number;
}

/** Bound TCP monitor. */
export class Monitor extends ManagedObject {
  /** Monitor type recorded by the driver. */
  readonly type: string;
  readonly interval: number;
  readonly timeout: number;
  /** Read both configured durations with a revision. Throws if either cannot be established exactly. */
  readTiming(): MonitorTiming;
}

/** Bound BIG-IP DNS pool. */
export class DnsPool extends ManagedObject {
  readonly recordType: string;
  readonly memberNames: string[];
}

/** Bound BIG-IP DNS Wide IP. */
export class WideIp extends ManagedObject {
  readonly recordType: string;
  readonly pools: DnsPool[];
}

/** Read operations bound to one authority and carrier. */
export class Adaptor {
  readonly authority: string;
  readonly driver: Driver;
  reference(kind: ObjectKind, path: string | ObjectPath): ManagedObject;
  virtualServer(path: string | ObjectPath): VirtualServer;
  pool(path: string | ObjectPath): Pool;
  rule(path: string | ObjectPath): Rule;
  monitor(path: string | ObjectPath): Monitor;
  dnsPool(path: string | ObjectPath): DnsPool;
  wideIp(path: string | ObjectPath): WideIp;
  resolve(id: ObjectId): ManagedObject;
  observe(id: ObjectId, fields: string[]): Projection;
  /** Sample both legs of connections to a listener port using native REST. */
  sampleConnections(listenerPort: number): ConnectionSample;
  route(template: string, ...parameters: string[]): Route;
}

/** Unique inspection query arguments. */
export type Query = URLSearchParams | Record<string, string | number | boolean>;

/** A bound, read-only catalogue route. */
export class Route {
  readonly template: string;
  readonly parameters: readonly string[];
  /** Read the collection or resource with optional query arguments. */
  get(query?: Query): RestResponse;
  /** Read the response headers for the bound route. */
  head(query?: Query): RestResponse;
  /** Inspect the methods this route advertises. */
  options(query?: Query): RestResponse;
  /** Preview the exact encoded request target without opening a connection. */
  requestTarget(query?: Query): string;
}

/** Native HTTP inspection result. */
export class RestResponse {
  readonly status: number;
  readonly headerEntries: ReadonlyArray<readonly [string, string]>;
  readonly headers: Headers;
  /** Body bytes as returned by the REST driver. */
  readonly body: Uint8Array;
  text(): string;
  json(): JsonValue;
}

/** Desired topology whose endpoint fields can contain native Endpoint values. */
export interface DesiredManifest {
  application: string;
  revision: string;
  authorities: Record<string, Authority>;
  sites: Array<{ name: string; listener: ObjectId; dnsMember: ObjectId }>;
  publication: ObjectId;
  objects: Array<{
    id: ObjectId; desired: Record<string, JsonValue | Endpoint | Array<Endpoint | {name: string; address: Endpoint}>>;
    requires?: ObjectId[]; borrowed?: boolean;
  }>;
}

/** Connected read targets or a fixture for an estate transaction. */
export type EstateTarget = { drivers: Record<string, Driver> } | {
  observed?: Array<{ id: ObjectId; observation: Observation }>;
  reject?: ObjectId;
  failVerification?: ObjectId;
  rollbackAfterApply?: boolean;
  blockDrain?: boolean;
};

/** Identity of a planned object with a qualified path within its authority. */
export class EstateObjectId implements ObjectId {
  constructor(id: ObjectId);
  readonly authority: string;
  readonly partition: string;
  readonly kind: ObjectKind;
  readonly name: string;
  readonly path: ObjectPath | null;
}

/** Planned object, its prerequisites, and whether it activates traffic. */
export interface EstatePlanStep extends PlanStep {
  id: EstateObjectId;
  requires: EstateObjectId[];
}

/** One operation in a preview, with the reason for a blocked action. */
export interface EstatePreviewStep extends EstatePlanStep {
  action: PreviewStep["action"];
  reason: PreviewStep["reason"];
}

/** Per-change read diagnostic from a connected preview. */
export interface ReadDiagnostic {
  id: EstateObjectId;
  message: string;
  classification: string | null;
  delivery: string | null;
}

/** Result of a fixture deployment or compensation. */
export interface DeploymentOutcome {
  mode: "apply" | "rollback" | "complete" | "rolled_back";
  failure: string | null;
  pending: EstateObjectId[];
  writes: Array<{ object: EstateObjectId; restoring: boolean; applied: boolean }>;
  observed: Array<{ id: EstateObjectId; observation: Observation }>;
}

/** Estate bound to its desired topology and deployment target. */
export class Estate {
  preview(): { steps: EstatePreviewStep[]; diagnostics: ReadDiagnostic[] };
  check(): { ready: boolean; blockers: Array<{ id: EstateObjectId | null; reason: string }> };
  deploy(): DeploymentOutcome;
  rehearse(): DeploymentOutcome;
}

/** One blue/green or canary release over a typed topology. */
export interface NativeRelease {
  topology: DesiredManifest;
  blueRevision: string;
  greenRevision: string;
  ingress: Record<string, Ingress>;
  rollout: Rollout;
}

/** A candidate and its allocation in basis points. */
export interface TrafficWeight {
  target: EstateObjectId;
  basisPoints: number;
}

/** One rollout stage with allocations indexed by site. */
export interface ReleaseStage {
  number: number;
  promotion: boolean;
  estateRevision: string;
  steps: EstatePlanStep[];
  allocations: Map<string, { ingress: EstateObjectId; before: TrafficWeight[]; after: TrafficWeight[] }>;
}

/** Typed plan for all stages of a rollout. */
export interface ReleasePlan {
  application: string;
  blueRevision: string;
  greenRevision: string;
  stages: ReleaseStage[];
}

/** Optional execution counts and CPU cycles for one event and priority. */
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
export interface RuleTiming {
  path: string;
  generation: bigint | null;
  events: EventTiming[];
  warning: string | null;
}

/** The local member and software version verified around the stats read. */
export interface DeviceIdentity {
  member: string;
  version: string;
  build: string;
}

/** Appliance identity and counters from one connected read. */
export interface TimingSample {
  device: DeviceIdentity;
  timing: RuleTiming;
}

/** An IP address, with optional route domain and port. */
export interface ConnectionEndpoint {
  readonly ip: string;
  readonly routeDomain: number | null;
  readonly port: number | null;
}

/** Counters relative to the appliance on one leg. */
export interface LegCounters {
  readonly bytesReceived: bigint | null;
  readonly bytesSent: bigint | null;
  readonly packetsReceived: bigint | null;
  readonly packetsSent: bigint | null;
}

/** Managed endpoints and counters for one connection. */
export interface Connection {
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
  readonly connections: readonly Connection[];
  readonly warning: string | null;
}

/** Connection table and appliance identity from one read. */
export interface ConnectionSample {
  readonly device: Readonly<DeviceIdentity>;
  readonly table: ConnectionTable;
}

/** Input for a captured event replay. */
export interface Capture {
  virtualPath: string;
  rule: string;
  event: string;
  records: string;
  newestFirst?: boolean;
}

/** Replay report with full-width native counters. */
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

/** Captured bytecode and command map as native byte arrays. */
export interface Bytecode {
  code: Uint8Array;
  source: Uint8Array;
  commandCount: number;
  commandMap: Uint8Array;
  commandMapOffsets: [number, number, number, number];
  literals?: Uint8Array[];
}

/** Decoded instruction with its source and branch addresses. */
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

/** Decoded bytecode and navigation by address. */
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

/** Layered client over an installed native or in-process request function. */
export class ManagementClient {
  /** Bind a v21 template and query to an encoded request target without a connection. */
  restRequestTarget(template: string, parameters?: readonly string[], query?: Query): string;
  constructor(request: (operation: string, input: unknown) => unknown);
  adaptor(options: { authority: string; driver: Driver }): Adaptor;
  endpoint(source: string): Endpoint;
  endpoints(sources: string[]): Endpoint[];
  monitorPolicy(expression: string): NativeMonitorPolicy;
  estate(manifest: DesiredManifest | Manifest, target?: EstateTarget): Estate;
  planRelease(release: NativeRelease | Release): ReleasePlan;
  /** Decode the original JSON body of a saved rule stats response. */
  parseRuleTiming(rule: string, document: string): RuleTiming;
  replay(capture: Capture): ReplayReport;
  disassemble(bytecode: Bytecode): DecodedBytecode;
}

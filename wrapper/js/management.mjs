// SPDX-License-Identifier: MIT

/** A field the selected driver could not qualify. */
export class ProjectionError extends Error {
  constructor(id, property, state) {
    super(`${id.name}: cannot establish ${property} (${state})`);
    this.id = id;
    this.property = property;
    this.state = state;
  }
}

/** An administrative folder including its partition. */
export class Folder {
  constructor(path) {
    this.path = path;
    const [partition, ...segments] = pathParts(path, 1);
    this.partition = partition;
    this.segments = Object.freeze(segments);
    Object.freeze(this);
  }

  /** Return the enclosing folder, or null at the partition root. */
  get parent() {
    return this.segments.length ? new Folder(this.path.slice(0, this.path.lastIndexOf("/"))) : null;
  }

  toString() { return this.path; }
}

function pathParts(path, minimum) {
  const parts = path.split("/").slice(1);
  if (!path.startsWith("/") || parts.length < minimum || parts.some(part => !part || part === "." || part === "..")) {
    throw new TypeError(`expected a qualified BIG-IP path: ${path}`);
  }
  return parts;
}

/** A qualified object path independent of the appliance carrier. */
export class ObjectPath {
  constructor(path) {
    this.path = path;
    this.name = pathParts(path, 2).at(-1);
    this.folder = new Folder(path.slice(0, path.lastIndexOf("/")));
    Object.freeze(this);
  }

  get partition() { return this.folder.partition; }

  /** Resolve a relative reference within the containing folder. */
  resolve(reference) {
    if (reference instanceof ObjectPath) return reference;
    return new ObjectPath(reference.startsWith("/") ? reference : `${this.folder}/${reference}`);
  }

  toString() { return this.path; }
}

/** Parsed BIG-IP endpoint. Missing ports and route domains are null. */
export class Endpoint {
  constructor(source, fields) {
    this.source = source;
    this.address = fields.address;
    this.family = fields.family;
    this.folder = fields.folder === null ? null : new Folder(fields.folder);
    this.routeDomain = fields.route_domain;
    this.port = fields.port;
    this.portSpelling = fields.port_spelling;
    Object.freeze(this);
  }

  get ip() { return this.family === null ? null : this.address; }
  get hostname() { return this.family === null ? this.address : null; }
  get partition() { return this.folder?.partition ?? null; }

  toString() { return this.source; }
  toJSON() { return this.source; }
}

/** Read-only saved configuration in SCF, UCS or QKView format. */
export class ArchiveDriver {
  constructor(path, { format = "scf", passphrase } = {}) {
    this.configuration = Object.freeze({
      kind: "archive", path, format, ...(passphrase === undefined ? {} : { passphrase }),
    });
  }
}

/** Direct iControl REST connection settings. */
export class RestDriver {
  constructor({ host, username, password, port, verifyTLS = true, timeoutSeconds }) {
    this.configuration = Object.freeze({
      kind: "rest", host, username, password, port, verify_tls: verifyTLS, timeout_seconds: timeoutSeconds,
    });
  }
}

/** A read-only tmsh carrier via SSH or the native REST utility. */
export class TmshDriver {
  static overSSH({ host, username, password, port, knownHosts }) {
    return new TmshDriver({ kind: "ssh", host, username, password, port, known_hosts: knownHosts });
  }

  /**
   * Use a REST connection for managed read-only tmsh commands.
   * @param {RestDriver} driver HTTPS connection settings.
   * @returns {TmshDriver}
   */
  static overREST(driver) {
    if (!(driver instanceof RestDriver)) throw new TypeError("expected a direct REST driver");
    return new TmshDriver({ ...driver.configuration, tmsh: true });
  }

  constructor(configuration) { this.configuration = Object.freeze(configuration); }
}

/** A source and target reference in the managed object graph. */
export class ObjectLink {
  constructor(parent, property, target) {
    this.parent = parent;
    this.property = property;
    this.target = target;
    Object.freeze(this);
  }
}

/** An object identity bound to a read adaptor. */
export class ManagedObject {
  constructor(adaptor, path, kind) {
    this.adaptor = adaptor;
    this.path = new ObjectPath(String(path));
    this.id = Object.freeze({
      authority: adaptor.authority, partition: this.path.partition, kind, name: String(this.path),
    });
  }

  get folder() { return this.path.folder; }
  get partition() { return this.path.partition; }

  /** Read selected fields with their observed revision and availability. */
  observe(...fields) { return this.adaptor.observe(this.id, fields); }

  _property(property) {
    const { observation } = this.observe(property);
    if (observation.state !== "present" || !Object.hasOwn(observation.value, property)) {
      throw new ProjectionError(this.id, property, observation.state);
    }
    return observation.value[property];
  }
}

/** Listener and linked objects from one managed read of a virtual server. */
export class VirtualReadback {
  constructor(revision, destination, pool, rules) {
    /**
     * @type {string}
     * @readonly
     */
    this.revision = revision;
    /**
     * @type {Endpoint}
     * @readonly
     */
    this.destination = destination;
    /**
     * @type {Pool|null}
     * @readonly
     */
    this.pool = pool;
    /**
     * @type {Rule[]}
     * @readonly
     */
    this.rules = Object.freeze(rules);
    Object.freeze(this);
  }
}

/** A virtual server and its outgoing pool and iRule references. */
export class VirtualServer extends ManagedObject {
  get destination() { return this.adaptor.client.endpoint(this._property("destination")); }

  get pool() {
    return this._poolReference(this._property("pool"));
  }

  get poolLink() {
    const pool = this.pool;
    return pool === null ? null : new ObjectLink(this, "pool", pool);
  }

  get rules() { return this._ruleReferences(this._property("rule_paths")); }

  /**
   * Read the listener, optional pool and ordered iRules with one revision.
   * @returns {VirtualReadback}
   * @throws {ProjectionError} If the driver cannot establish all fields.
   */
  readConfiguration() {
    const { observation: { state, revision, value } } = this.observe("destination", "pool", "rule_paths");
    if (state !== "present" || !revision || typeof value?.destination !== "string"
        || !(value.pool === null || typeof value.pool === "string")
        || !Array.isArray(value.rule_paths) || !value.rule_paths.every(path => typeof path === "string")) {
      throw new ProjectionError(this.id, "configuration", state);
    }
    return new VirtualReadback(revision, this.adaptor.client.endpoint(value.destination),
      this._poolReference(value.pool), this._ruleReferences(value.rule_paths));
  }

  _poolReference(reference) {
    return reference === null ? null : this.adaptor.pool(this.path.resolve(reference));
  }

  _ruleReferences(paths) { return paths.map(path => this.adaptor.rule(this.path.resolve(path))); }
}

/** A configured pool member, including unresolved names. */
export class PoolMember {
  constructor(pool, name, endpoint) {
    this.parent = pool;
    this.name = name;
    this.endpoint = endpoint;
    Object.freeze(this);
  }

  get property() { return "members"; }
}

/** Configured members and monitor policy from one read-only observation. */
export class PoolReadback {
  constructor(revision, members, policy) {
    /**
     * Revision established by the read.
     * @type {string}
     * @readonly
     */
    this.revision = revision;
    /**
     * Configured members in reported order.
     * @type {PoolMember[]}
     * @readonly
     */
    this.members = Object.freeze(members);
    /**
     * Configured policy.
     * @type {{mode: string, minimum: number|null, monitors: ObjectPath[]}}
     * @readonly
     */
    this.monitorPolicy = policy;
    Object.freeze(this);
  }
}

function poolMembers(pool, rows) {
  const values = rows.flatMap(row => row.endpoint === null ? [] : [row.endpoint]);
  const endpoints = pool.adaptor.client.endpoints(values);
  let index = 0;
  return rows.map(({ name, endpoint }) => new PoolMember(pool, name, endpoint === null ? null : endpoints[index++]));
}

/** An LTM pool with named members and its associated monitors. */
export class Pool extends ManagedObject {
  /**
   * Configured members, with a null endpoint when the address is unresolved.
   * @type {PoolMember[]}
   * @throws {BindingError} If the driver cannot verify the collection pages.
   */
  get members() { return poolMembers(this, this._property("member_endpoints")); }

  /**
   * Read members and monitor policy together. REST rechecks the policy and
   * pool generation around the paged members read.
   * @returns {PoolReadback}
   * @throws {ProjectionError} If either field cannot be established.
   */
  readConfiguration() {
    const { observation: { state, revision, value } } = this.observe("member_endpoints", "monitor_policy");
    if (state !== "present" || !revision || !Array.isArray(value?.member_endpoints) || value.monitor_policy == null) {
      throw new ProjectionError(this.id, "configuration", state);
    }
    return new PoolReadback(revision, poolMembers(this, value.member_endpoints), monitorPolicy(value.monitor_policy));
  }

  /** Read endpoint-shaped member names as written in the configuration. */
  get configuredEndpoints() { return this.adaptor.client.endpoints(this._property("members")); }

  get destinations() { return this.members.flatMap(member => member.endpoint === null ? [] : [member.endpoint]); }
  get monitorPolicy() { return monitorPolicy(this._property("monitor_policy")); }
  get monitors() { return this.monitorPolicy.monitors.map(path => this.adaptor.monitor(this.path.resolve(path))); }
}

/** A source-bearing iRule. */
export class Rule extends ManagedObject {
  /** Read the configured iRule source as text. @type {string} */
  get source() { return this._property("source"); }

  /**
   * Read event counters and verify the appliance identity around the read.
   * @returns {TimingSample}
   */
  sampleTiming() {
    const { client, driver } = this.adaptor;
    if (!(driver instanceof RestDriver)) throw new TypeError("rule timing requires direct REST");
    const result = client._request("profile_timing_sample", { driver: driver.configuration, rule: this.id.name });
    return { device: result.device, timing: ruleTiming(result.timing) };
  }
}

/** Configured probe timing from one monitor observation. */
export class MonitorTiming {
  constructor(revision, interval, timeout) {
    /**
     * Revision established by the read.
     * @type {string}
     * @readonly
     */
    this.revision = revision;
    /**
     * Probe interval in seconds.
     * @type {number}
     * @readonly
     */
    this.interval = interval;
    /**
     * Failure timeout in seconds.
     * @type {number}
     * @readonly
     */
    this.timeout = timeout;
    Object.freeze(this);
  }
}

/** A TCP monitor with probe timing in seconds. */
export class Monitor extends ManagedObject {
  /** Read the monitor type recorded by the driver. */
  get type() { return this._property("type"); }

  /** Read the configured probe interval in seconds. @type {number} */
  get interval() { return this._property("interval"); }
  get timeout() { return this._property("timeout"); }

  /**
   * Read the interval, timeout and revision together. Durations must be
   * representable as exact JavaScript integers.
   * @returns {MonitorTiming}
   * @throws {ProjectionError} If either field cannot be established exactly.
   */
  readTiming() {
    const { observation: { state, revision, value } } = this.observe("interval", "timeout");
    if (state !== "present" || !revision || !Number.isSafeInteger(value?.interval) || !Number.isSafeInteger(value?.timeout)) {
      throw new ProjectionError(this.id, "timing", state);
    }
    return new MonitorTiming(revision, value.interval, value.timeout);
  }
}

/** A BIG-IP DNS pool with server-qualified member names. */
export class DnsPool extends ManagedObject {
  get recordType() { return this._property("record_type"); }
  get memberNames() { return this._property("members"); }
}

/** A BIG-IP Wide IP with outgoing DNS pool references. */
export class WideIp extends ManagedObject {
  get recordType() { return this._property("record_type"); }
  get pools() { return this._property("pools").map(path => this.adaptor.dnsPool(this.path.resolve(path))); }
}

const objectClasses = new Map([
  ["virtual", VirtualServer], ["pool", Pool], ["rule", Rule], ["monitor", Monitor],
  ["dns_pool", DnsPool], ["wide_ip", WideIp],
]);

/** Managed reads over one authority and one interchangeable driver. */
export class Adaptor {
  constructor(client, { authority, driver }) {
    this.client = client;
    this.authority = authority;
    this.driver = driver;
  }

  reference(kind, path) {
    const Type = objectClasses.get(kind) ?? ManagedObject;
    return new Type(this, path, kind);
  }

  virtualServer(path) { return this.reference("virtual", path); }
  pool(path) { return this.reference("pool", path); }
  rule(path) { return this.reference("rule", path); }
  monitor(path) { return this.reference("monitor", path); }
  dnsPool(path) { return this.reference("dns_pool", path); }
  wideIp(path) { return this.reference("wide_ip", path); }

  resolve(id) {
    const object = this.reference(id.kind, id.name);
    if (id.authority !== this.authority || id.partition !== object.partition) {
      throw new TypeError("identity belongs to another authority or partition");
    }
    return object;
  }

  observe(id, fields) {
    return this.client._request("managed_observe", { id, fields, driver: this.driver.configuration });
  }

  /**
   * Read both legs of connections to a listener port using native REST.
   * @param {number} listenerPort Listener port from 0 to 65535.
   * @returns {ConnectionSample} Counters and verified appliance identity.
   */
  sampleConnections(listenerPort) {
    if (!(this.driver instanceof RestDriver)) throw new TypeError("connection sampling requires direct REST");
    if (!Number.isInteger(listenerPort) || listenerPort < 0 || listenerPort > 65535) {
      throw new RangeError("listenerPort must be an integer from 0 to 65535");
    }
    const result = this.client._request("connection_sample", {
      driver: this.driver.configuration, listener_port: listenerPort,
    });
    return Object.freeze({ device: Object.freeze(result.device), table: connectionTable(result.table) });
  }

  route(template, ...parameters) {
    if (!(this.driver instanceof RestDriver)) throw new TypeError("route inspection requires direct REST");
    return new Route(this, template, parameters);
  }
}

function restBinding(template, parameters, query) {
  const entries = query instanceof URLSearchParams ? [...query.entries()] : Object.entries(query);
  if (new Set(entries.map(([name]) => name)).size !== entries.length) {
    throw new TypeError("route queries accept one value per name");
  }
  return {
    route: template, parameters,
    query: Object.fromEntries(entries.map(([name, value]) => [name, String(value)])),
  };
}

/** A catalogue route bound to its native REST path parameters. */
export class Route {
  constructor(adaptor, template, parameters) {
    this.adaptor = adaptor;
    this.template = template;
    this.parameters = Object.freeze([...parameters]);
  }

  /** Read the collection or resource with optional query arguments. */
  get(query) { return this._inspect("GET", query); }
  /** Read the response headers for the bound route. */
  head(query) { return this._inspect("HEAD", query); }
  /** Inspect the methods this route advertises. */
  options(query) { return this._inspect("OPTIONS", query); }

  /** Preview the exact encoded target without inspecting the route. */
  requestTarget(query) {
    return this.adaptor.client.restRequestTarget(this.template, this.parameters, query);
  }

  _inspect(method, query = {}) {
    return new RestResponse(this.adaptor.client._request("rest_inspect", {
      driver: this.adaptor.driver.configuration, method,
      ...restBinding(this.template, this.parameters, query),
    }));
  }
}

/** Inspected HTTP response with status, repeated headers and native bytes. */
export class RestResponse {
  constructor({ status, headers, encoding, body, body_base64 }) {
    this.status = status;
    this.headerEntries = headers;
    this.headers = new Headers(headers);
    this.body = body_base64 !== undefined || encoding === "base64"
      ? Uint8Array.from(atob(body_base64 ?? body), byte => byte.charCodeAt(0))
      : new TextEncoder().encode(encoding === "json" ? JSON.stringify(body) : body);
  }

  text() { return new TextDecoder().decode(this.body); }
  json() { return JSON.parse(this.text()); }
}

function monitorPolicy(policy) {
  return {
    mode: policy.mode, minimum: policy.minimum ?? null,
    monitors: (policy.monitors ?? []).map(path => new ObjectPath(path)),
  };
}

function hex(bytes) {
  return Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");
}

/**
 * Counters for one event and priority.
 * @typedef {object} EventTiming
 * @property {string} event Event name.
 * @property {bigint|null} priority Handler priority.
 * @property {bigint|null} executions Total invocations.
 * @property {bigint|null} failures Failure count.
 * @property {bigint|null} aborts Abort count.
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
 * @property {string|null} warning Appliance warning when reported.
 */

/**
 * Local appliance identity verified during a read.
 * @typedef {object} DeviceIdentity
 * @property {string} member Local member identity.
 * @property {string} version Running software version.
 * @property {string} build Running software build.
 */

/**
 * Verified device and timing counters from one sample.
 * @typedef {object} TimingSample
 * @property {DeviceIdentity} device Device identity.
 * @property {RuleTiming} timing Event counters.
 */

function optionalCounter(value) {
  return value === null ? null : BigInt(value);
}

function ruleTiming(timing) {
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
 * IP endpoint and optional scope and service.
 * @typedef {object} ConnectionEndpoint
 * @property {string} ip Canonical IPv4 or IPv6 address.
 * @property {number|null} routeDomain BIG-IP route domain.
 * @property {number|null} port TCP or UDP port.
 */

/**
 * Counters relative to the appliance on one leg.
 * @typedef {object} LegCounters
 * @property {bigint|null} bytesReceived Incoming bytes.
 * @property {bigint|null} bytesSent Outgoing bytes.
 * @property {bigint|null} packetsReceived Incoming packets.
 * @property {bigint|null} packetsSent Outgoing packets.
 */

/**
 * Managed client and origin legs.
 * @typedef {object} Connection
 * @property {ConnectionEndpoint} client External client.
 * @property {ConnectionEndpoint} listener Listening endpoint.
 * @property {ConnectionEndpoint|null} appliance Appliance source on the origin leg.
 * @property {ConnectionEndpoint|null} origin Backend endpoint.
 * @property {LegCounters} clientLeg Client-facing counters.
 * @property {LegCounters} originLeg Origin-facing counters.
 * @property {number|null} ipProtocol IP protocol number.
 * @property {bigint|null} idleSeconds Idle time in seconds.
 * @property {string|null} slot Appliance slot.
 * @property {bigint|null} tmm Traffic management microkernel index.
 */

/**
 * Connections to a listener port.
 * @typedef {object} ConnectionTable
 * @property {number} listenerPort Requested listener port.
 * @property {ReadonlyArray<Connection>} connections Managed connection rows.
 * @property {string|null} warning Appliance warning when reported.
 */

/**
 * Connection table and appliance identity from one read.
 * @typedef {object} ConnectionSample
 * @property {DeviceIdentity} device Verified appliance identity.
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

function connectionTable(table) {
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

/** Layered client over the shared Rust request interface. */
export class ManagementClient {
  /** Supply a synchronous function that returns an unwrapped binding result. */
  constructor(request) { this._request = request; }

  /** Bind a v21 template and query to an encoded request target without a connection. */
  restRequestTarget(template, parameters = [], query = {}) {
    return this._request("rest_bind", restBinding(template, parameters, query));
  }

  /** Bind a driver to one configuration authority. */
  adaptor(options) { return new Adaptor(this, options); }

  /** Parse an address, optional route domain and port using the BIG-IP dialect. */
  endpoint(source) { return new Endpoint(source, this._request("endpoint_parse", source)); }

  /** Parse multiple endpoints in one request. */
  endpoints(sources) {
    if (!sources.length) return [];
    return this._request("endpoint_parse", sources).map((fields, index) => new Endpoint(sources[index], fields));
  }

  /** Parse a monitor expression and return linked object paths. */
  monitorPolicy(expression) { return monitorPolicy(this._request("monitor_policy", expression)); }

  /** Bind a topology to drivers or an isolated rehearsal fixture. */
  estate(manifest, target) { return new Estate(this, manifest, target); }

  /** Plan traffic allocation for a progressive application release. */
  planRelease(release) {
    return releasePlan(this._request("application_plan", {
      topology: manifestInput(release.topology), blue_revision: release.blueRevision ?? release.blue_revision,
      green_revision: release.greenRevision ?? release.green_revision, ingress: release.ingress, rollout: release.rollout,
    }));
  }

  /**
   * Decode the original JSON body of a saved rule stats response.
   * @param {string} rule Qualified rule path.
   * @param {string} document Original JSON text.
   * @returns {RuleTiming} Event timing rows and optional counters as bigint values.
   */
  parseRuleTiming(rule, document) {
    return ruleTiming(this._request("profile_timing_decode", { rule, document }));
  }

  /** Replay records with lossless counters and raw timestamp values. */
  replay(capture) {
    const report = this._request("profile_replay", {
      virtual_path: capture.virtualPath, rule: capture.rule, event: capture.event,
      records: capture.records, newest_first: capture.newestFirst,
    });
    const stackCounts = rows => rows.map(({ stack, count }) => ({ stack, count: BigInt(count) }));
    return {
      frames: report.frames.map(row => ({
        frame: row.frame, subject: row.subject, parent: row.parent, firstLine: row.first_line,
        lastLine: row.last_line, flow: row.flow, tmm: row.tmm,
        firstRawTime: BigInt(row.first_raw_time),
        lastRawTime: row.last_raw_time === null ? null : BigInt(row.last_raw_time),
      })),
      instructions: report.instructions,
      commandStacks: stackCounts(report.command_stacks),
      opcodeStacks: stackCounts(report.opcode_stacks),
      malformedLines: report.malformed_lines, incompleteEvents: report.incomplete_events,
      unattributedRecords: report.unattributed_records, captureNotices: report.capture_notices,
    };
  }

  /** Decode bytecode and link instructions to source spans and branch targets. */
  disassemble(bytecode) {
    const encoded = this._request("profile_disassemble", {
      code_hex: hex(bytecode.code), source_hex: hex(bytecode.source),
      command_count: bytecode.commandCount, command_map_hex: hex(bytecode.commandMap),
      command_map_offsets: bytecode.commandMapOffsets, literal_hex: bytecode.literals?.map(hex),
    });
    return new DecodedBytecode(encoded);
  }
}

/** Identity of a planned object within one configuration authority. */
export class EstateObjectId {
  #path;

  constructor({ authority, partition, kind, name }) {
    this.authority = authority;
    this.partition = partition;
    this.kind = kind;
    this.name = name;
    this.#path = null;
    if (name.startsWith(`/${partition}/`)) {
      try {
        this.#path = new ObjectPath(name);
      } catch (error) {
        if (!(error instanceof TypeError)) throw error;
      }
    }
    Object.freeze(this);
  }

  /** Qualified path if supplied by the authority. @type {ObjectPath|null} */
  get path() { return this.#path; }
}

function estateStep({ id, requires, ...step }) {
  return { ...step, id: new EstateObjectId(id), requires: requires.map(value => new EstateObjectId(value)) };
}

function deploymentOutcome(result) {
  return {
    ...result,
    pending: result.pending.map(id => new EstateObjectId(id)),
    writes: result.writes.map(({ object, ...write }) => ({ ...write, object: new EstateObjectId(object) })),
    observed: result.observed.map(({ id, observation }) => ({ id: new EstateObjectId(id), observation })),
  };
}

/** A bound estate with a connected read target or an isolated fixture. */
export class Estate {
  constructor(client, manifest, target = {}) {
    this.client = client;
    this.manifest = manifest;
    this.target = target;
  }

  _input() {
    const { drivers, observed, reject, failVerification, rollbackAfterApply, blockDrain } = this.target;
    return drivers === undefined ? {
      manifest: manifestInput(this.manifest), observed, reject, fail_verification: failVerification,
      rollback_after_apply: rollbackAfterApply, block_drain: blockDrain,
    } : {
      manifest: manifestInput(this.manifest), drivers: Object.fromEntries(
        Object.entries(drivers).map(([authority, driver]) => [authority, driver.configuration]),
      ),
    };
  }

  /** Resolve the ordered changes and any observation errors. */
  preview() {
    if (this.target.drivers !== undefined) {
      const result = this.client._request("estate_preview_drivers", this._input());
      return {
        steps: result.steps.map(estateStep),
        diagnostics: result.diagnostics.map(({ id, message, class: classification, delivery }) => ({
          id: new EstateObjectId(id), message, classification, delivery,
        })),
      };
    }
    const { manifest, observed } = this._input();
    const steps = this.client._request("estate_preview", { manifest, observed });
    return { steps: steps.map(estateStep), diagnostics: [] };
  }

  /** Check capabilities and deployment inputs. */
  check() {
    const { ready, blockers } = this.client._request(
      this.target.drivers === undefined ? "estate_check_fixture" : "estate_check_deployment", this._input(),
    );
    return {
      ready, blockers: blockers.map(({ id, reason }) => ({ id: id === null ? null : new EstateObjectId(id), reason })),
    };
  }

  /** Run an isolated fixture deployment or return the connected deployment guard. */
  deploy() {
    return deploymentOutcome(this.client._request(
      this.target.drivers === undefined ? "estate_deploy_fixture" : "estate_deploy", this._input(),
    ));
  }

  /** Exercise apply and compensation against an isolated fixture. */
  rehearse() {
    if (this.target.drivers !== undefined) throw new TypeError("rehearsal requires a fixture");
    return deploymentOutcome(this.client._request("estate_rehearse", this._input()));
  }
}

function manifestInput(manifest) {
  return {
    ...manifest,
    sites: manifest.sites.map(({ name, listener, dnsMember, dns_member }) => ({
      name, listener, dns_member: dnsMember ?? dns_member,
    })),
  };
}

function releasePlan(result) {
  const weights = entries => entries.map(({ target, basis_points }) => ({ target: new EstateObjectId(target), basisPoints: basis_points }));
  return {
    application: result.application, blueRevision: result.blue_revision, greenRevision: result.green_revision,
    stages: result.stages.map(stage => ({
      number: stage.stage, promotion: stage.promotion, estateRevision: stage.estate_revision,
      steps: stage.steps.map(estateStep),
      allocations: new Map(Object.entries(stage.allocations).map(([site, allocation]) => [
        site, { ingress: new EstateObjectId(allocation.ingress), before: weights(allocation.before), after: weights(allocation.after) },
      ])),
    })),
  };
}

/** Decoded bytecode with direct navigation by address and branch target. */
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

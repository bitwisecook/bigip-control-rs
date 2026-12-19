// SPDX-License-Identifier: MIT

// The adaptor. The package exports it through adaptor/index.mjs.

import { deprecated, frozen, then } from "../internal.mjs";
import { asyncDispose } from "./call.mjs";
import { OpenAdaptor } from "./open-adaptor.mjs";
import { ObjectPath } from "../model/index.mjs";
import { RestDriver, TmshDriver, driverSettings } from "../transport/transport.mjs";
import { Route } from "../driver/rest.mjs";
import { TmshWriter, tmshQuery } from "../driver/tmsh.mjs";
import { appliedDeclaration, declaredComparison, declaredPath, observedApplication } from "../driver/declared.mjs";
import { SecretError, resolveSecret } from "../secret/secret.mjs";
import { connectionTable, ruleTiming } from "../profile/profile.mjs";

/** The driver cannot establish a field. `state` is the state of the observation. */
export class ProjectionError extends Error {
  constructor(id, property, state) {
    super(`${id.name}: cannot establish ${property} (${state})`);
    this.id = id;
    this.property = property;
    this.state = state;
  }
}

/** Direct iControl REST, through the library or through an exchange of the user. */
function isDirectREST(driver) {
  return driver instanceof RestDriver || typeof driver._invoke === "function";
}

/** Link from one managed object to another. `property` names the field that holds the link. */
export class ObjectLink {
  constructor(parent, property, target) {
    this.parent = parent;
    this.property = property;
    this.target = target;
    Object.freeze(this);
  }
}

/**
 * Object identity bound to one adaptor. Each access to a configured field, such as `Pool.members`, is a new read.
 *
 * With an `Exchange`, each read gives a Promise of its result. Thus use `await pool.members`.
 */
export class ManagedObject {
  constructor(adaptor, path, kind) {
    this.adaptor = adaptor;
    this.path = new ObjectPath(String(path));
    this.id = Object.freeze({ authority: adaptor.authority, kind, name: String(this.path) });
  }

  get folder() { return this.path.folder; }
  get partition() { return this.path.partition; }

  /** Read fields in one observation, which gives their state and revision. */
  observe(...fields) { return this.adaptor.observe(this.id, fields); }

  _property(property) {
    return then(this.observe(property), ({ observation }) => {
      if (observation.state !== "present" || !Object.hasOwn(observation.value, property)) {
        throw new ProjectionError(this.id, property, observation.state);
      }
      return observation.value[property];
    });
  }
}

/** Listener and linked objects of a virtual server from one observation. */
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

/** LTM virtual server with links to its pool and iRules. */
export class VirtualServer extends ManagedObject {
  get destination() {
    return then(this._property("destination"), destination => this.adaptor.client.endpoint(destination));
  }

  get pool() {
    return then(this._property("pool"), reference => this._poolReference(reference));
  }

  get poolLink() {
    return then(this.pool, pool => pool === null ? null : new ObjectLink(this, "pool", pool));
  }

  get rules() { return then(this._property("rule_paths"), paths => this._ruleReferences(paths)); }

  /**
   * Read the listener, optional pool and ordered iRules in one observation, so that they share a revision.
   * @returns {VirtualReadback}
   * @throws {ProjectionError} If the driver cannot establish all the fields.
   */
  readConfiguration() {
    return then(this.observe("destination", "pool", "rule_paths"), ({ observation: { state, revision, value } }) => {
      if (state !== "present" || !revision || typeof value?.destination !== "string"
          || !(value.pool === null || typeof value.pool === "string")
          || !Array.isArray(value.rule_paths) || !value.rule_paths.every(path => typeof path === "string")) {
        throw new ProjectionError(this.id, "configuration", state);
      }
      return new VirtualReadback(revision, this.adaptor.client.endpoint(value.destination),
        this._poolReference(value.pool), this._ruleReferences(value.rule_paths));
    });
  }

  _poolReference(reference) {
    return reference === null ? null : this.adaptor.pool(this.path.resolve(reference));
  }

  _ruleReferences(paths) { return paths.map(path => this.adaptor.rule(this.path.resolve(path))); }
}

/** Configured pool member. `endpoint` is null when the address is unresolved. */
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
     * Revision of the observation.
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
     * Configured monitor policy.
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

/** LTM pool with named members and links to its monitors. */
export class Pool extends ManagedObject {
  /**
   * Configured members. `endpoint` is null when the address is unresolved.
   * @type {PoolMember[]}
   * @throws {BindingError} If the driver cannot make sure that the collection is complete.
   */
  get members() { return then(this._property("member_endpoints"), rows => poolMembers(this, rows)); }

  /**
   * Read members and monitor policy in one observation. REST reads the members
   * in pages, so the driver reads the pool generation and policy again after the
   * last page. If one of them changed, the read fails.
   * @returns {PoolReadback}
   * @throws {ProjectionError} If the driver cannot establish the two fields.
   */
  readConfiguration() {
    return then(this.observe("member_endpoints", "monitor_policy"), ({ observation: { state, revision, value } }) => {
      if (state !== "present" || !revision || !Array.isArray(value?.member_endpoints) || value.monitor_policy == null) {
        throw new ProjectionError(this.id, "configuration", state);
      }
      return new PoolReadback(revision, poolMembers(this, value.member_endpoints), monitorPolicy(value.monitor_policy));
    });
  }

  /** Endpoints parsed from the member names in the configuration. */
  get configuredEndpoints() {
    return then(this._property("members"), members => this.adaptor.client.endpoints(members));
  }

  get destinations() {
    return then(this.members, members => members.flatMap(({ endpoint }) => endpoint === null ? [] : [endpoint]));
  }

  get monitorPolicy() { return then(this._property("monitor_policy"), monitorPolicy); }

  get monitors() {
    return then(this.monitorPolicy,
      ({ monitors }) => monitors.map(path => this.adaptor.monitor(this.path.resolve(path))));
  }
}

/** LTM iRule. */
export class Rule extends ManagedObject {
  /**
   * Source text of the iRule.
   * @type {string}
   */
  get source() { return this._property("source"); }

  /**
   * Read event counters. The driver compares the device identity before and after
   * the read, so that all the counters come from one device.
   * @returns {TimingSample}
   * @throws {TypeError} If the driver is not a RestDriver.
   * @throws {BindingError} With code `wrong_device` if the device changes.
   */
  sampleTiming() {
    if (!isDirectREST(this.adaptor.driver)) throw new TypeError("rule timing requires direct REST");
    return then(this.adaptor._request("profile_timing_sample", { rule: this.id.name }),
      ({ device, timing }) => ({ device, timing: ruleTiming(timing) }));
  }
}

/** Interval and timeout of a monitor from one observation. */
export class MonitorTiming {
  constructor(revision, interval, timeout) {
    /**
     * Revision of the observation.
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

/** LTM TCP monitor. The interval and timeout are in seconds. */
export class Monitor extends ManagedObject {
  /** Monitor type that the driver reports. */
  get type() { return this._property("type"); }

  /**
   * Probe interval in seconds.
   * @type {number}
   */
  get interval() { return this._property("interval"); }
  get timeout() { return this._property("timeout"); }

  /**
   * Read the interval and timeout in one observation.
   * @returns {MonitorTiming}
   * @throws {ProjectionError} If a duration is not available or is not a safe integer.
   */
  readTiming() {
    return then(this.observe("interval", "timeout"), ({ observation: { state, revision, value } }) => {
      if (state !== "present" || !revision || !Number.isSafeInteger(value?.interval) || !Number.isSafeInteger(value?.timeout)) {
        throw new ProjectionError(this.id, "timing", state);
      }
      return new MonitorTiming(revision, value.interval, value.timeout);
    });
  }
}

/** BIG-IP DNS pool. Each member name includes its server. */
export class DnsPool extends ManagedObject {
  get recordType() { return this._property("record_type"); }
  get memberNames() { return this._property("members"); }
}

/** BIG-IP DNS wide IP with links to its pools. */
export class WideIp extends ManagedObject {
  get recordType() { return this._property("record_type"); }

  get pools() {
    return then(this._property("pools"), paths => paths.map(path => this.adaptor.dnsPool(this.path.resolve(path))));
  }
}

// Each class with the kind or the family of kinds that it reads.
const objectClasses = [
  ["ltm/virtual", VirtualServer], ["ltm/pool", Pool], ["ltm/rule", Rule], ["ltm/monitor/", Monitor],
  ["gtm/pool/", DnsPool], ["gtm/wideip/", WideIp],
];

// The names of the kinds before they were in catalogue form. They go in the next minor version.
const retiredKinds = new Map([
  ["virtual", "ltm/virtual"], ["pool", "ltm/pool"], ["rule", "ltm/rule"], ["monitor", "ltm/monitor/tcp"],
  ["dns_pool", "gtm/pool/*"], ["wide_ip", "gtm/wideip/*"],
]);

function catalogueKind(kind) {
  const current = retiredKinds.get(kind);
  if (current === undefined) return String(kind);
  globalThis.process?.emitWarning?.(`the kind "${kind}" is deprecated: use "${current}"`, "DeprecationWarning");
  return current;
}

function classOf(kind) {
  const found = objectClasses.find(([family]) => family.endsWith("/") ? kind.startsWith(family) : kind === family);
  return found?.[1] ?? ManagedObject;
}

const opened = new WeakMap();

function openOf(adaptor) {
  const state = opened.get(adaptor);
  if (state === undefined) {
    throw new TypeError("this adaptor comes from createClient().adaptor: use Adaptor.open(drivers) for the device");
  }
  return state;
}

/**
 * The adaptor. `Adaptor.open(drivers)` opens it, and `adaptor.device(authority)` gives a device, which loads views
 * and makes transactions. Each call that does I/O gives a Promise and takes `{ signal }`.
 *
 * The older form, from `createClient().adaptor({ authority, driver })`, has managed reads of one authority through
 * one driver, the write of a secret, and tmsh. It is deprecated.
 */
export class Adaptor {
  constructor(client, { authority, driver }) {
    this.client = client;
    this.authority = authority;
    this.driver = driver;
  }

  /**
   * Opens an adaptor for drivers keyed by authority. A list is the order of the drivers of that authority: a read uses
   * the next driver only when the one before it did not send.
   * @param {Record<string, Driver|Driver[]>|Map<string, Driver|Driver[]>} drivers A `RestDriver`, a `TmshDriver` or an
   * `ArchiveDriver` over a `Connection`, or a list of REST and tmsh drivers, for each authority.
   * @param {object} [options] Settings.
   * @param {Providers} [options.providers] The journal, the resolver of secrets and the credentials function. By
   * default a journal in memory.
   * @param {AbortSignal} [options.signal] Stops the wait.
   * @returns {Promise<Adaptor>}
   */
  static async open(drivers, { providers = null, signal } = {}) {
    const handle = await OpenAdaptor.open(drivers, { providers, signal }, false);
    const adaptor = Object.create(Adaptor.prototype);
    opened.set(adaptor, new OpenAdaptor(handle, false));
    return adaptor;
  }

  /** The device of an authority. No I/O. */
  device(authority) { return openOf(this).device(authority); }

  /** Finds a run by its ID, from this or another process. */
  run(id, options) {
    try {
      return openOf(this).run(id, options);
    } catch (error) {
      return Promise.reject(error);
    }
  }

  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  recover(options) {
    try {
      return openOf(this).recover(options);
    } catch (error) {
      return Promise.reject(error);
    }
  }

  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  async close() { opened.get(this)?.close(); }

  async [asyncDispose]() { await this.close(); }

  reference(kind, path) {
    const text = catalogueKind(kind);
    const Type = classOf(text);
    return new Type(this, path, text);
  }

  virtualServer(path) { return this.reference("ltm/virtual", path); }
  pool(path) { return this.reference("ltm/pool", path); }
  rule(path) { return this.reference("ltm/rule", path); }
  monitor(path) { return this.reference("ltm/monitor/tcp", path); }
  dnsPool(path) { return this.reference("gtm/pool/*", path); }
  wideIp(path) { return this.reference("gtm/wideip/*", path); }

  resolve(id) {
    const object = this.reference(id.kind, id.name);
    if (id.authority !== this.authority) throw new TypeError("identity belongs to another authority");
    return object;
  }

  observe(id, fields) { return this._request("managed_observe", { id, fields }); }

  _request(operation, input) {
    // A driver that the library did not make, such as the archive reader of the browser package, has no settings:
    // its own client answers the request.
    const { client, driver } = this;
    return typeof driver._invoke === "function" ? driver._invoke(operation, input)
      : client._request(operation, { driver: driverSettings.get(driver), ...input });
  }

  /**
   * Read any component of tmsh: its configuration, its state or its manual page. The driver can use SSH, iControl REST
   * or an exchange of the user. With an `Exchange`, this gives a Promise.
   * @param {TmshQuery} query What to read.
   * @returns {TmshOutput}
   * @throws {TypeError} If the driver reads an archive, or a field of the query is not correct.
   * @throws {BindingError} If the query is not valid, or tmsh refuses it.
   */
  tmsh(query) {
    if (!this._isDevice) throw new TypeError("an archive has no tmsh");
    return then(this._request("tmsh_read", { query: tmshQuery(query) }), frozen);
  }

  /**
   * Make a writer that changes the device through tmsh. This opens no connection.
   * @param {object} [options] Settings.
   * @param {number} [options.limitSeconds=30] Longest time for one change.
   * @returns {TmshWriter}
   * @throws {TypeError} If the driver reads an archive.
   */
  tmshWriter(options) {
    if (!this._isDevice) throw new TypeError("an archive cannot be changed");
    return new TmshWriter(this, options);
  }

  get _isDevice() { return isDirectREST(this.driver) || this.driver instanceof TmshDriver; }

  /**
   * Write a secret to one field of an object that exists. Only the driver gets the value, from its `secrets`. This
   * then reads the field again, and makes sure that the device encrypted the value. It does not save the
   * configuration.
   * @param {string} component Component, such as `ltm monitor http`.
   * @param {string|ObjectPath} object Object, such as `/Common/probe`.
   * @param {string} field Field, such as `password`.
   * @param {SecretToken} token Secret.
   * @returns {Promise<SecretState>}
   * @throws {SecretError} If the value is not available or is not on the device.
   * @throws {TypeError} If the driver reads an archive, or the token is not a `SecretToken`.
   * @throws {BindingError} If the connection fails, or the field is not for a secret.
   * @throws {Error} If the bridge process stops before it answers. The device possibly has the value.
   */
  async writeSecret(component, object, field, token) {
    const { driver } = this;
    if (!this._isDevice) throw new TypeError("an archive cannot be changed");
    const value = await resolveSecret(driver.secrets, token);
    try {
      const target = { component, object: String(object), field };
      return (await this._request("secret_write", { target, token, value: value.reveal() })).state;
    } catch (error) {
      const reason = error.detail?.secret?.reason;
      if (reason === undefined) throw error;
      throw new SecretError(reason, error.message, error.cause === undefined ? undefined : { cause: error.cause });
    } finally {
      value.clear();
    }
  }

  /**
   * Read the two legs of each connection to a listener port.
   * @param {number} listenerPort Listener port from 0 to 65535.
   * @returns {ConnectionSample} Counters and the device identity, which is the same before and after the read.
   * @throws {TypeError} If the driver is not a RestDriver.
   */
  sampleConnections(listenerPort) {
    if (!isDirectREST(this.driver)) throw new TypeError("connection sampling requires direct REST");
    if (!Number.isInteger(listenerPort) || listenerPort < 0 || listenerPort > 65535) {
      throw new RangeError("listenerPort must be an integer from 0 to 65535");
    }
    return then(this._request("connection_sample", { listener_port: listenerPort }),
      ({ device, table }) => Object.freeze({ device: Object.freeze(device), table: connectionTable(table) }));
  }

  /**
   * Read the path of each application of the Declarative API.
   * @returns {DeclaredApplications}
   * @throws {TypeError} If the driver is not a RestDriver.
   * @throws {BindingError} If the read fails or the device changes during it.
   */
  declaredApplications() {
    return then(this._declared("declared_applications"), ({ device, applications }) =>
      frozen({ device, applications: applications.map(path => new ObjectPath(path)) }));
  }

  /**
   * Read an application as it is now.
   * @param {string|ObjectPath} application Path of the application, such as `/Common/shop`.
   * @returns {DeclaredApplicationRead}
   * @throws {TypeError} If the driver is not a RestDriver or the path is not valid.
   * @throws {BindingError} If the read fails or the device changes during it.
   */
  declaredApplication(application) {
    return then(this._declared("declared_application", { application: String(declaredPath(application)) }), read =>
      frozen({ device: read.device, application: observedApplication(read.application) }));
  }

  /**
   * Find what prevents a plan on this device. This changes nothing.
   * @param {DeclaredPlan} plan Plan from `ManagementClient.planDeclared`.
   * @returns {DeclaredCheck}
   * @throws {TypeError} If the driver is not a RestDriver.
   * @throws {BindingError} If a read fails or the device changes during it.
   */
  checkDeclared({ previous, desired }) {
    return then(this._declared("declared_check", { previous, desired }), check => frozen({
      device: check.device, ready: check.ready, comparison: declaredComparison(check.comparison),
      blockers: check.blockers.map(({ reason, message, partition = null, resource = null }) =>
        ({ reason, message, partition, resource })),
    }));
  }

  /**
   * Check a plan, send its request, and compare the result with the declaration.
   *
   * No device is qualified for a write yet. Thus a plan that needs a request always causes an error with the code `deployment_blocked`, and sends nothing.
   * @param {DeclaredPlan} plan Plan from `ManagementClient.planDeclared`.
   * @param {object} [options]
   * @param {boolean} [options.onlyWriter] Set it to true only if nothing else changes the
   * application or its objects until this method returns.
   * @returns {AppliedDeclaration}
   * @throws {TypeError} If the driver is not a RestDriver. This method does not accept an Exchange.
   * @throws {BindingError} If the plan is blocked or refused, or its result is not known.
   */
  applyDeclared({ previous, desired }, { onlyWriter = false } = {}) {
    if (!(this.driver instanceof RestDriver)) throw new TypeError("a change needs a RestDriver of the library");
    return appliedDeclaration(this._declared("declared_apply", { previous, desired, only_writer: onlyWriter }));
  }

  _declared(operation, input = {}) {
    if (!isDirectREST(this.driver)) throw new TypeError("the Declarative API requires direct REST");
    return this._request(operation, input);
  }

  route(template, ...parameters) {
    if (!isDirectREST(this.driver)) throw new TypeError("route inspection requires direct REST");
    return new Route(this, template, parameters);
  }
}

// Properties that read the device for each access go in the next minor version.
for (const [Type, names] of [
  [VirtualServer, ["destination", "pool", "poolLink", "rules"]],
  [Pool, ["members", "configuredEndpoints", "destinations", "monitorPolicy", "monitors"]],
  [Rule, ["source"]],
  [Monitor, ["type", "interval", "timeout"]],
  [DnsPool, ["recordType", "memberNames"]],
  [WideIp, ["recordType", "pools"]],
]) {
  for (const name of names) {
    const descriptor = Object.getOwnPropertyDescriptor(Type.prototype, name);
    if (descriptor?.get === undefined) continue;
    const read = descriptor.get;
    Object.defineProperty(Type.prototype, name, {
      ...descriptor,
      get() {
        deprecated(`${Type.name}.${name}`, "device.load({ keys }) and the field of the loaded view");
        return read.call(this);
      },
    });
  }
}

export function monitorPolicy(policy) {
  return {
    mode: policy.mode, minimum: policy.minimum ?? null,
    monitors: (policy.monitors ?? []).map(path => new ObjectPath(path)),
  };
}

// SPDX-License-Identifier: MIT

/** The driver cannot establish a field. `state` is the state of the observation. */
export class ProjectionError extends Error {
  constructor(id, property, state) {
    super(`${id.name}: cannot establish ${property} (${state})`);
    this.id = id;
    this.property = property;
    this.state = state;
  }
}

/** Absolute folder path. `segments` does not include the partition. */
export class Folder {
  constructor(path) {
    this.path = path;
    const [partition, ...segments] = pathParts(path, 1);
    this.partition = partition;
    this.segments = Object.freeze(segments);
    Object.freeze(this);
  }

  /** Parent folder, or null at the partition root. */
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

/** Qualified object path. It is the same for each driver. */
export class ObjectPath {
  constructor(path) {
    this.path = path;
    this.name = pathParts(path, 2).at(-1);
    this.folder = new Folder(path.slice(0, path.lastIndexOf("/")));
    Object.freeze(this);
  }

  get partition() { return this.folder.partition; }

  /** Resolve a reference. A relative reference starts at the folder of this object. */
  resolve(reference) {
    if (reference instanceof ObjectPath) return reference;
    return new ObjectPath(reference.startsWith("/") ? reference : `${this.folder}/${reference}`);
  }

  toString() { return this.path; }
}

/** Parsed BIG-IP endpoint. An absent port or route domain is null, and an explicit zero stays zero. */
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

// The settings of each driver of the library, which hold its password or passphrase. A property would let
// `console.log` and `JSON.stringify` show them, also through each object that holds the driver.
const driverSettings = new WeakMap();
const inspectSymbol = Symbol.for("nodejs.util.inspect.custom");

/** The settings that the bridge gets for a driver of the library. */
function settingsOf(driver) {
  const settings = driverSettings.get(driver);
  if (settings === undefined) throw new TypeError("expected a driver of the library");
  return settings;
}

/** What a driver shows in `console.log` and `JSON.stringify`: never a password or a passphrase. */
function shownSettings(driver) {
  const { kind, host, port, path, format, tmsh } = settingsOf(driver);
  return Object.fromEntries(Object.entries({ kind, host, port, path, format, tmsh })
    .filter(([, value]) => value !== undefined));
}

/** Read-only driver for a saved SCF, UCS or QKView file. The passphrase decrypts a UCS. */
export class ArchiveDriver {
  constructor(path, { format = "scf", passphrase } = {}) {
    driverSettings.set(this, Object.freeze({
      kind: "archive", path, format, ...(passphrase === undefined ? {} : { passphrase }),
    }));
  }

  toJSON() { return shownSettings(this); }
  [inspectSymbol](depth, options, inspect) { return `ArchiveDriver ${inspect(shownSettings(this), options)}`; }
}

/**
 * iControl REST connection settings. The defaults are port 443, TLS verification and a timeout of 30 seconds.
 * `secrets` is the resolver for `Adaptor.writeSecret`.
 */
export class RestDriver {
  #secrets;

  constructor({ host, username, password, port, verifyTLS = true, timeoutSeconds, secrets = null }) {
    driverSettings.set(this, Object.freeze({
      kind: "rest", host, username, password, port, verify_tls: verifyTLS, timeout_seconds: timeoutSeconds,
    }));
    this.#secrets = secrets;
  }

  toJSON() { return shownSettings(this); }
  [inspectSymbol](depth, options, inspect) { return `RestDriver ${inspect(shownSettings(this), options)}`; }

  /**
   * Resolver that gets the value of a token. `console.log` does not show it.
   * @type {SecretSource|null}
   */
  get secrets() { return this.#secrets; }
}

/** tmsh driver over SSH or over the iControl REST utility. Only SSH can write a secret. */
export class TmshDriver {
  #secrets;

  static overSSH({ host, username, password, port, knownHosts, secrets }) {
    return new TmshDriver({ kind: "ssh", host, username, password, port, known_hosts: knownHosts }, secrets);
  }

  /**
   * Run tmsh over HTTPS.
   * @param {RestDriver} driver HTTPS connection settings.
   * @returns {TmshDriver}
   */
  static overREST(driver) {
    if (!(driver instanceof RestDriver)) throw new TypeError("expected a direct REST driver");
    return new TmshDriver({ ...settingsOf(driver), tmsh: true }, driver.secrets);
  }

  constructor(configuration, secrets = null) {
    driverSettings.set(this, Object.freeze({ ...configuration }));
    this.#secrets = secrets;
  }

  toJSON() { return shownSettings(this); }
  [inspectSymbol](depth, options, inspect) { return `TmshDriver ${inspect(shownSettings(this), options)}`; }

  /**
   * Resolver that gets the value of a token. `console.log` does not show it.
   * @type {SecretSource|null}
   */
  get secrets() { return this.#secrets; }
}

/** Apply a function to the result of a read. A driver of the user gives a Promise of the result. */
function then(result, change) {
  return result instanceof Promise ? result.then(change) : change(result);
}

/** Direct iControl REST, through the library or through a driver of the user. */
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
 * With a `CustomRestDriver`, each read gives a Promise of its result. Thus use `await pool.members`.
 */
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

function declaredPath(application) {
  const path = new ObjectPath(String(application));
  if (path.folder.parent !== null) throw new TypeError(`${path} is not an application path such as /Common/shop`);
  return path;
}

/**
 * All the objects of one application of the BIG-IP 21.1 Declarative API.
 *
 * A resource has a REST `kind`, such as `tm:ltm:pool`, and `properties` with the `name` of the object,
 * without a path, and its other REST properties. A field for a secret, such as `password`, contains a token
 * such as `{secret: "name"}` and not a value.
 */
export class Declaration {
  /**
   * @param {string|ObjectPath} application Path of the application, such as `/Common/shop`.
   * @param {Array<{kind: string, properties: object}>} resources Objects of the application. An object can also
   * have `fromData` and `serviceDiscovery`.
   * @param {object} [settings] Other fields that the Declarative API accepts for an application.
   */
  constructor(application, resources, settings = {}) {
    const reserved = ["name", "partition", "resources"].find(name => Object.hasOwn(settings, name));
    if (reserved) throw new TypeError(`${reserved} is not a setting`);
    /**
     * @type {ObjectPath}
     * @readonly
     */
    this.application = declaredPath(application);
    /**
     * @type {ReadonlyArray<{kind: string, properties: object}>}
     * @readonly
     */
    this.resources = Object.freeze([...resources]);
    /**
     * @type {object}
     * @readonly
     */
    this.settings = Object.freeze({ ...settings });
    Object.freeze(this);
  }

  /** The form that the device accepts. */
  toJSON() {
    const { partition, name } = this.application;
    return { ...this.settings, name, partition, resources: this.resources };
  }
}

/**
 * What a plan does to one object.
 * @typedef {object} DeclaredChange
 * @property {string} kind REST kind.
 * @property {string} name Name of the object.
 * @property {"add"|"update"|"remove"|"keep"} action Change of the object.
 * @property {string[]} properties Names of the properties that an update changes.
 */

/**
 * Difference between two declarations of one application. It does not prove that a device will accept the
 * desired declaration. For the plan that goes back, exchange the two declarations.
 * @typedef {object} DeclaredPlan
 * @property {ObjectPath} application Path of the application.
 * @property {"create"|"replace"|"delete"|"unchanged"} action Request of the plan. `unchanged` sends none.
 * @property {DeclaredChange[]} changes The desired objects in their order, and then the objects to remove.
 * @property {Declaration|null} previous Declaration that made the application.
 * @property {Declaration|null} desired Declaration that the plan applies.
 */

/**
 * Paths of the applications, and the device that reported them.
 * @typedef {object} DeclaredApplications
 * @property {DeviceIdentity} device Device identity.
 * @property {ObjectPath[]} applications Paths of the applications.
 */

/**
 * An application as the device reports it now, and not the declaration that made it. It shows a later change
 * to an object, and can include objects that the device made.
 * @typedef {object} ObservedApplication
 * @property {ObjectPath} application Path of the application.
 * @property {Array<{kind: string, path: ObjectPath, properties: object}>} resources Objects. Their properties
 * include defaults and read-only fields.
 * @property {object} settings Other fields that the device reports for the application.
 * @property {boolean} incomplete True if the device could not list the objects, and the driver read only the
 * declared objects.
 */

/**
 * One application and the device that reported it.
 * @typedef {object} DeclaredApplicationRead
 * @property {DeviceIdentity} device Device identity.
 * @property {ObservedApplication|null} application Application, or null if it does not exist.
 */

/**
 * Difference between a declaration and what the device reports.
 * @typedef {object} DeclaredComparison
 * @property {Array<{kind: string, name: string}>} missing Declared objects that the device does not report.
 * @property {Array<{kind: string, name: string}>} unexpected Reported objects that are not in the
 * declaration. The device makes some objects itself, for example a node for a pool member.
 * @property {Array<{kind: string, name: string, property: string,
 * doubt: "not_reported"|"different"|"additional"|"kept"}>} unconfirmed Declared properties that the read did
 * not confirm. The device ignores a property that it does not know, and then does not report it. `kept` means
 * that the replacement omits the property, and the read still has the previous value.
 * @property {boolean} incomplete True if the device could not list the objects. Then `unexpected` is empty, but
 * other objects can exist.
 * @property {boolean} confirmed True if the read confirmed all the declaration and the device listed no other object.
 */

/**
 * Why a plan cannot run now.
 * @typedef {object} DeclaredBlocker
 * @property {"unqualified"|"exists"|"absent"|"missing_partition"|"missing_resource"|"secret"|"other_writers"} reason Reason.
 * `unqualified` means that no test has proved a write on this device and build. `other_writers` means that the
 * options did not have `onlyWriter`. `secret` means that an object
 * uses a secret, and the driver cannot get its value.
 * @property {string} message Message for a person.
 * @property {string|null} partition Partition, for `missing_partition`.
 * @property {{kind: string, name: string}|null} resource Object, for `missing_resource` and `secret`.
 */

/**
 * What prevents a plan on a device.
 * @typedef {object} DeclaredCheck
 * @property {DeviceIdentity} device Device identity.
 * @property {boolean} ready True if nothing prevents the plan.
 * @property {DeclaredBlocker[]} blockers Reasons that prevent the plan.
 * @property {DeclaredComparison|null} comparison The previous declaration and the current application, or null
 * if one of them does not exist.
 */

/**
 * A change that the device accepted.
 * @typedef {object} AppliedDeclaration
 * @property {DeviceIdentity} device Device identity.
 * @property {ObjectPath} application Path of the application.
 * @property {"create"|"replace"|"delete"|"unchanged"} action Request of the plan.
 * @property {DeclaredComparison|null} comparison The desired declaration and the application after the
 * request, or null after a deletion. Look at `unconfirmed` before you depend on a value.
 */

/**
 * An application from a saved response, and its difference from a declaration.
 * @typedef {object} ComparedApplication
 * @property {ObservedApplication} application Application in the response.
 * @property {DeclaredComparison} comparison The declaration and the application.
 */

/**
 * `detail` of the error for a declaration or a plan that is not valid. It also has the string fields that the
 * reason refers to, for example `kind`, `name` and `property`. It never has the value of a secret.
 * @typedef {object} DeclarationFailure
 * @property {"path"|"kind"|"response_kind"|"properties"|"name"|"read_only"|"partition"|"secret"|"duplicate"
 * |"setting"|"no_declaration"|"applications"|"settings"|"no_resources"} reason Reason.
 */

/**
 * `detail` of the error for a change that did not run, or with a result that is not known.
 * @typedef {object} ApplyFailure
 * @property {"blocked"|"refused"|"uncertain"|"not_sent"} outcome `refused` means that a read shows the same
 * application. After `uncertain`, read the application before you do anything else.
 * @property {"NotSent"|"MaybeDelivered"|"Answered"} delivery How far the request came.
 * @property {string} [application] Path of the application. `not_sent` does not have it.
 * @property {DeclaredBlocker[]} [blockers] Reasons that prevent the plan, for `blocked`.
 * @property {object|null} [observed] Application after the change, for `uncertain`. It is null if the
 * application does not exist or the read failed. Its paths are strings.
 */

/**
 * Fields of an error from an operation on a declared application.
 * @typedef {DeclarationFailure|ApplyFailure} DeclaredFailure
 */

function frozen(value) {
  if (value !== null && typeof value === "object" && !Object.isFrozen(value)) {
    Object.values(value).forEach(frozen);
    Object.freeze(value);
  }
  return value;
}

function declaredPlan(client, { previous = null, desired = null }) {
  const plan = client._request("declared_plan", { previous, desired });
  return frozen({ ...plan, application: new ObjectPath(plan.application), previous, desired });
}

function declaredComparison(comparison) {
  if (comparison === null) return null;
  const { missing, unexpected, unconfirmed, incomplete } = comparison;
  const confirmed = !(incomplete || missing.length + unexpected.length + unconfirmed.length);
  return { missing, unexpected, unconfirmed, incomplete, confirmed };
}

function appliedDeclaration({ device, application, action, comparison }) {
  return frozen({ device, application: new ObjectPath(application), action, comparison: declaredComparison(comparison) });
}

function observedApplication(observed) {
  if (observed === null) return null;
  return {
    application: new ObjectPath(observed.application),
    resources: observed.resources.map(({ kind, path, properties }) => ({ kind, path: new ObjectPath(path), properties })),
    settings: observed.settings,
    incomplete: observed.incomplete,
  };
}

/**
 * Why a secret is not available, or why it is not on the device.
 * @typedef {"no_resolver"|"not_found"|"resolver_failed"|"invalid_value"|"unknown_secret"|"unknown_source"|
 * "not_allowed"|"invalid_location"|"invalid_token"|"not_written"|"refused"|"uncertain"|"unconfirmed"|
 * "not_encrypted"} SecretReason
 */

/**
 * How the device shows a field after the write. `not_shown` means that the device accepted the change, but does
 * not show the field. REST also ignores a field that the object does not have, so examine the name of the field.
 * @typedef {"encrypted"|"not_shown"} SecretState
 */

/**
 * A secret is not available, or is not on the device. The message never has the value.
 *
 * If a resolver failed, `cause` has its error. That error can repeat a part of the answer from the store, and
 * `console.error` prints it. Thus write only `reason` and `message` to a log.
 */
export class SecretError extends Error {
  /**
   * @param {SecretReason} reason Reason for the failure.
   * @param {string} message Message for a person.
   * @param {object} [options] Options of `Error`, such as `cause`.
   */
  constructor(reason, message, options) {
    super(message, options);
    this.name = "SecretError";
    /**
     * @type {SecretReason}
     * @readonly
     */
    this.reason = reason;
  }
}

/** Says which secret a field uses. Use it in a manifest or a declaration in place of the value. */
export class SecretToken {
  /**
   * @param {string} secret Name of the secret. If there is a source, it is a location in that source, such as
   * `kv/shop/probe#password`, or the ARN of a secret in AWS.
   * @param {object} [options] Source and version.
   * @param {string|null} [options.source] Name of the source with the location.
   * @param {string|null} [options.version] Version. Without one, the source selects it.
   */
  constructor(secret, { source = null, version = null } = {}) {
    /**
     * @type {string}
     * @readonly
     */
    this.secret = secret;
    /**
     * @type {string|null}
     * @readonly
     */
    this.source = source;
    /**
     * @type {string|null}
     * @readonly
     */
    this.version = version;
    Object.freeze(this);
  }

  /** The token as text for a person. */
  toString() {
    const { secret, source, version } = this;
    return `${secret}${source === null ? "" : ` in ${source}`}${version === null ? "" : ` version ${version}`}`;
  }

  /** The form in a plan. */
  toJSON() {
    return Object.fromEntries(Object.entries(this).filter(([, value]) => value !== null));
  }
}

/**
 * What a resolver needs to get one secret. Without a secret map, `location` is the text of the token, and `kind`,
 * `settings` and `application` are empty.
 * @typedef {object} SecretLookup
 * @property {string} location Where the secret is, such as its path in a store or its name.
 * @property {string} source Name of the source in the token or in the map, or empty text.
 * @property {string|null} version Version to get, or null if the store selects it.
 * @property {string} kind Kind of the source in the map, such as `vault`.
 * @property {Readonly<Record<string, string>>} settings Other fields of the source, such as its address and role.
 * @property {string} application Application that uses the secret.
 */

/**
 * Says where an agent gets each secret, and which application can use it. You maintain the map on the agent. It
 * has no secret value. Make one with `ManagementClient.secretMap`.
 */
export class SecretMap {
  #fields;

  constructor(client, source) {
    this.client = client;
    this.#fields = client._request("secret_map", source);
    /**
     * Kind of each source, by the name of the source.
     * @type {ReadonlyMap<string, string>}
     * @readonly
     */
    this.sources = new Map(Object.entries(this.#fields.sources).map(([name, { kind }]) => [name, kind]));
    /**
     * Names that a token can use without a source.
     * @type {ReadonlyArray<string>}
     * @readonly
     */
    this.names = Object.freeze(Object.keys(this.#fields.secrets));
    Object.freeze(this);
  }

  /**
   * Find the source and the location of a token. This does not connect to the source.
   * @param {string} application Application that uses the secret.
   * @param {SecretToken} token Secret.
   * @returns {SecretLookup}
   * @throws {SecretError} If the map does not permit the lookup.
   */
  lookup(application, token) {
    if (!(token instanceof SecretToken)) throw new TypeError("expected a SecretToken");
    const [{ lookup, refusal }] = this.client._request("secret_lookup", { map: this, application, tokens: [token] });
    if (refusal !== undefined) throw new SecretError(refusal.reason, refusal.message);
    return frozen(lookup);
  }

  /** The fields of the map. */
  toJSON() { return this.#fields; }
}

/**
 * Value of one secret. `JSON.stringify` refuses it, and no text form shows it. JavaScript cannot overwrite a
 * string, so each copy that is text stays in memory until the garbage collector removes it.
 */
export class SecretValue {
  #data;

  /** @param {string|Uint8Array} secret Secret. The value uses an array without a copy. */
  constructor(secret) {
    // An encoder replaces a half of a surrogate pair, and the device would then get a different secret.
    if (typeof secret === "string" ? /\p{Surrogate}/u.test(secret) : !(secret instanceof Uint8Array)) {
      throw new TypeError("a secret must be text or a Uint8Array");
    }
    this.#data = typeof secret === "string" ? new TextEncoder().encode(secret) : secret;
  }

  /** The secret as text. */
  reveal() { return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(this.#data); }

  /**
   * The bytes of the secret. `clear` overwrites this array.
   * @returns {Uint8Array}
   */
  revealBytes() { return this.#data; }

  /** Overwrite the bytes of the secret. A `using` statement does this at the end of its block. */
  clear() {
    this.#data.fill(0);
    this.#data = new Uint8Array();
  }

  [Symbol.dispose ?? Symbol.for("Symbol.dispose")]() { this.clear(); }

  toString() { return "SecretValue(hidden)"; }
  toJSON() { throw new TypeError("a SecretValue cannot be saved"); }
}

/**
 * What a resolver returns. Null and undefined mean that it does not have the secret. The library overwrites a
 * `Uint8Array` or a `SecretValue` after its use, so return a new one for each call.
 * @typedef {string|Uint8Array|SecretValue|null|undefined} FoundSecret
 */

/**
 * Function that does the same as `SecretResolver.resolve`. An error means that it cannot answer. The driver calls
 * it one time for each token in a change. Use a time limit for each request to a store.
 * @callback SecretResolverFunction
 * @param {SecretLookup} lookup Location of the secret.
 * @returns {FoundSecret|Promise<FoundSecret>} Secret.
 */

/**
 * Gets secrets from one place, such as a store or a file. For your store, write a class with this method.
 * @typedef {object} SecretResolver
 * @property {SecretResolverFunction} resolve Gets one secret.
 */

/**
 * Resolver, or a function that does the same.
 * @typedef {SecretResolver|SecretResolverFunction} SecretSource
 */

function callResolver(resolver, lookup) {
  return typeof resolver === "function" ? resolver(lookup) : resolver.resolve(lookup);
}

/** BIG-IP reads empty text as no password, and `$M$` as a value that it encrypted. */
function isPermitted(value) {
  try {
    const text = value.reveal();
    return text !== "" && !text.startsWith("$M$");
  } catch {
    return false;
  }
}

async function askResolver(resolver, lookup, token) {
  let value;
  try {
    const found = (await callResolver(resolver, lookup)) ?? null;
    value = found === null || found instanceof SecretValue ? found : new SecretValue(found);
  } catch (cause) {
    // An agent is also a resolver, and its error already has a reason.
    if (cause instanceof SecretError) throw cause;
    throw new SecretError("resolver_failed", `the secret resolver failed for ${token}`, { cause });
  }
  if (value === null) throw new SecretError("not_found", `the secret resolver does not have ${token}`);
  if (!isPermitted(value)) {
    value.clear();
    throw new SecretError("invalid_value", `the value for ${token} is empty, is not text or starts with $M$`);
  }
  return value;
}

/**
 * Get the value of a token as `Adaptor.writeSecret` does. Use this to test a resolver, or if your program sends a
 * secret itself. Call `clear` after you use the value.
 * @param {SecretSource|null} resolver Resolver.
 * @param {SecretToken} token Secret.
 * @returns {Promise<SecretValue>}
 * @throws {SecretError} If the resolver does not give a value that is permitted.
 */
export async function resolveSecret(resolver, token) {
  if (!(token instanceof SecretToken)) throw new TypeError("expected a SecretToken");
  if (resolver == null) throw new SecretError("no_resolver", `${token} needs a driver with a secret resolver`);
  const { secret: location, source, version } = token;
  return askResolver(resolver,
    frozen({ location, source: source ?? "", version, kind: "", settings: {}, application: "" }), token);
}

/**
 * Ask other resolvers in order, and return the first value. This asks the next resolver only if one does not have
 * the secret. A resolver that fails stops the search, because the next one can have an old value.
 */
export class ChainSecretResolver {
  #resolvers;

  /** @param {...SecretSource} resolvers Resolvers in their order. */
  constructor(...resolvers) { this.#resolvers = resolvers; }

  /**
   * @param {SecretLookup} lookup Location of the secret.
   * @returns {Promise<FoundSecret>}
   */
  async resolve(lookup) {
    for (const resolver of this.#resolvers) {
      const found = (await callResolver(resolver, lookup)) ?? null;
      if (found !== null) return found;
    }
    return null;
  }
}

/**
 * Secret map with a resolver for each kind of source. Use it in an agent that serves more than one application.
 * @example
 * const agent = new SecretAgent(client.secretMap(readFileSync("agent.toml", "utf8")), {
 *   vault: ({ settings, location }) => readVault(settings.address, location),
 * });
 * await agent.check("checkout", new SecretToken("checkout-probe")); // before the first write
 * const driver = new RestDriver({ host, username, password, secrets: agent.forApplication("checkout") });
 */
export class SecretAgent {
  #resolvers;

  /**
   * @param {SecretMap} map Secret map.
   * @param {Record<string, SecretSource>} resolvers Resolver for each kind of source, such as `vault`.
   */
  constructor(map, resolvers) {
    /**
     * @type {SecretMap}
     * @readonly
     */
    this.map = map;
    this.#resolvers = new Map(Object.entries(resolvers));
  }

  /**
   * Resolver for the driver that writes for one application. If the source does not have the secret, it gives null,
   * so that a `ChainSecretResolver` asks the next resolver. Each other failure stops the chain.
   * @param {string} application Application that uses the secrets.
   * @returns {SecretResolverFunction}
   */
  forApplication(application) {
    return async ({ location, source, version }) => {
      try {
        return await this.get(application, new SecretToken(location, { source: source || null, version }));
      } catch (error) {
        if (error instanceof SecretError && error.reason === "not_found") return null;
        throw error;
      }
    };
  }

  /**
   * Make sure that the agent can supply a secret now. This gets the value and discards it, because only a read
   * shows that the source gives the secret.
   * @param {string} application Application that uses the secret.
   * @param {SecretToken} token Secret.
   * @returns {Promise<void>}
   * @throws {SecretError} If the agent cannot supply the secret.
   */
  async check(application, token) { (await this.get(application, token)).clear(); }

  /**
   * Get the value of a secret. A driver that has a resolver from `forApplication` calls this itself. Call `clear`
   * after you use the value.
   * @param {string} application Application that uses the secret.
   * @param {SecretToken} token Secret.
   * @returns {Promise<SecretValue>}
   * @throws {SecretError} If the agent cannot supply the secret.
   */
  async get(application, token) {
    const lookup = this.map.lookup(application, token);
    const resolver = this.#resolvers.get(lookup.kind);
    if (resolver === undefined) {
      throw new SecretError("no_resolver", `${token} needs a secret resolver for the kind ${lookup.kind}`);
    }
    return askResolver(resolver, lookup, token);
  }
}

/**
 * How far a change came. `NotSent`: the device did not get it. `MaybeDelivered`: the result is not known, so read the
 * objects before you send another change. `Answered`: the device refused it.
 * @typedef {"NotSent"|"MaybeDelivered"|"Answered"} TmshDelivery
 */

/**
 * The device did not confirm a change of a `TmshWriter`. The message has no value of a secret. `cause` has the error
 * below this one.
 */
export class TmshError extends Error {
  /**
   * @param {TmshDelivery} delivery How far the change came.
   * @param {string} message Reason.
   * @param {object} [options] Options of `Error`, such as `cause`.
   */
  constructor(delivery, message, options) {
    super(message, options);
    /**
     * @type {TmshDelivery}
     * @readonly
     */
    this.delivery = delivery;
  }
}

/**
 * Part of a tmsh request after the component and the name. A string is one name, option or value, and the library adds
 * the necessary quotes. An array is a list or a group of settings, which tmsh has in braces. A `SecretToken` is the
 * place for a secret, after an option such as `password`. Only SSH permits it.
 * @typedef {string|SecretToken|TmshArgument[]} TmshArgument
 */

/**
 * Read of one component. Without a name and a pattern, it reads the objects in all folders.
 * @typedef {object} TmshQuery
 * @property {"list"|"show"|"help"} [action] `list`, which is the default, reads configuration, and all properties if
 * there are no arguments. `show` reads the state or the statistics, with exact numbers. `help` reads the manual page.
 * @property {string} component Component, such as `ltm pool`, a module such as `ltm`, or `/` for all modules.
 * @property {string|ObjectPath} [name] One object. The library refuses a pattern here.
 * @property {string} [pattern] Objects with a name that agrees, such as `/Common/web*`.
 * @property {string|Folder} [folder] Objects in one folder and in the folders below it.
 * @property {TmshArgument[]} [arguments] For example the names of properties.
 * @property {boolean} [withoutDefaults] Leaves out each setting with its default value, as a saved configuration does.
 */

/**
 * Command that can change a device. The device decides if a component accepts the verb.
 * @typedef {object} TmshCommand
 * @property {string} verb `cp`, `create`, `delete`, `generate`, `install`, `load`, `modify`, `mv`, `publish`,
 * `reset-stats`, `restart`, `revoke`, `run`, `save`, `send-mail`, `start`, `stop`, `uninstall`, `reboot`, `shutdown`
 * or `save-to-file`. The last three have no component.
 * @property {string} [component] Component, such as `ltm pool`.
 * @property {string|ObjectPath} [name] One object. The library refuses a name that can select more than one.
 * @property {string} [pattern] Each object of one folder with a name that agrees, such as `/Common/web*`.
 * @property {TmshArgument[]} [arguments] What follows the name.
 * @property {TmshQuery} [query] For `save-to-file`, a `show` query. Its output goes to a new file in `/shared`.
 * @property {string} [file] For `save-to-file`, the name of the file, without a folder.
 */

/**
 * One object in an output.
 * @typedef {object} TmshEntry
 * @property {string} header Text before the brace, such as `ltm pool web`.
 * @property {string|null} name Name with its folder, if the object has one.
 * @property {string} body Text in the braces. For an iRule, this is its source.
 * @property {Array<string[]>} settings Names and values in their order, as tmsh writes them. A value that is a
 * list or a group has its braces. The source of an iRule has no settings.
 */

/**
 * Output of a query.
 * @typedef {object} TmshOutput
 * @property {string} text Text as tmsh wrote it, without the warnings.
 * @property {string[]} warnings Warnings, for example that a component is deprecated.
 * @property {string[]} options Options that the library added and the component accepted. Without `raw`, tmsh can
 * round a number.
 * @property {TmshEntry[]|null} entries Objects, or null if the text is a table or other text.
 */

const queryFields = { action: "action", component: "component", name: "name", pattern: "pattern", folder: "folder",
  arguments: "arguments", withoutDefaults: "without_defaults" };
const commandFields = { verb: "verb", component: "component", name: "name", pattern: "pattern",
  arguments: "arguments", query: "query", file: "file" };

/** Without this check, a name that is undefined by mistake would select all the objects. */
function tmshFields(value, names, type) {
  return Object.fromEntries(Object.entries(value).map(([name, field]) => {
    if (!Object.hasOwn(names, name)) throw new TypeError(`a ${type} has no field ${name}`);
    if (field == null) throw new TypeError(`the field ${name} of a ${type} has no value`);
    if (name === "arguments") return [name, tmshArguments(field)];
    if (name === "query") return [name, tmshQuery(field)];
    return [names[name], typeof field === "object" ? String(field) : field];
  }));
}

function tmshArguments(values) {
  if (!Array.isArray(values)) throw new TypeError("the arguments of a tmsh request must be an array");
  return values.map(value => {
    if (typeof value === "string" || value instanceof SecretToken) return value;
    if (Array.isArray(value)) return tmshArguments(value);
    throw new TypeError("a tmsh argument must be a string, an array or a SecretToken");
  });
}

function tmshQuery(query) { return { action: "list", ...tmshFields(query, queryFields, "TmshQuery") }; }

function tmshTokens(values) {
  return values.flatMap(value => Array.isArray(value) ? tmshTokens(value) : value instanceof SecretToken ? [value] : []);
}

/** Adds the delivery to an error that has none, for example because the bridge process stopped. */
function tmshError(error) {
  const isRefused = typeof error.code === "string" && "detail" in error;
  const delivery = error.detail?.tmsh?.delivery
    ?? (isRefused || ["ENOENT", "EACCES"].includes(error.code) ? "NotSent" : "MaybeDelivered");
  return new TmshError(delivery, error.message, { cause: error.cause ?? error });
}

/**
 * Changes a device through tmsh. `Adaptor.tmshWriter` makes one.
 *
 * Each method sends its change one time. It does not read the objects before or after, and it does not save the
 * configuration. To save it, run `{ verb: "save", component: "sys config" }`.
 * @example
 * const writer = adaptor.tmshWriter();
 * const change = { verb: "modify", component: "ltm pool", name: "/Common/web",
 *   arguments: ["members", "add", ["192.0.2.1:80", ["description", "web server 1"]]] };
 * await writer.transaction([change], "validate"); // the device finds the errors, and changes nothing
 * await writer.run(change);
 */
export class TmshWriter {
  #adaptor;
  #limitSeconds;

  /**
   * @param {Adaptor} adaptor Adaptor of the device.
   * @param {object} [options] Settings.
   * @param {number} [options.limitSeconds=30] Longest time for one change. Over iControl REST, a request also has the
   * limit of its connection.
   */
  constructor(adaptor, { limitSeconds = 30 } = {}) {
    if (!(limitSeconds > 0 && Number.isFinite(limitSeconds))) throw new RangeError("limitSeconds must be more than zero");
    this.#adaptor = adaptor;
    this.#limitSeconds = limitSeconds;
  }

  /**
   * Run one command.
   * @param {TmshCommand} command Command.
   * @returns {Promise<string>} Text that tmsh wrote.
   * @throws {TmshError} If the command is not valid, or the device did not confirm it.
   * @throws {SecretError} If a secret is not available. Then the device did not get the change.
   */
  async run(command) {
    const fields = tmshFields(command, commandFields, "TmshCommand");
    return this.#change({ action: "run", command: fields }, [fields]);
  }

  /**
   * Run commands in one transaction. Each one must create, modify or delete one object.
   * @param {TmshCommand[]} commands Commands.
   * @param {"validate"|"apply"} mode `validate` finds the errors and changes nothing. `apply` makes all the changes or
   * none.
   * @returns {Promise<void>}
   * @throws {TmshError} If a command is not valid, or the device did not confirm the transaction.
   * @throws {SecretError} If a secret is not available. Then the device did not get the change.
   */
  async transaction(commands, mode) {
    const list = commands.map(command => tmshFields(command, commandFields, "TmshCommand"));
    await this.#change({ action: "transaction", commands: list, mode }, list);
  }

  /**
   * Merge configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do not send a secret
   * over iControl REST: the process list of the device shows the text for a short time.
   * @param {string} configuration Text.
   * @param {"validate"|"apply"} mode As in `transaction`.
   * @returns {Promise<void>}
   * @throws {TmshError} If the device did not confirm the merge.
   */
  async merge(configuration, mode) { await this.#change({ action: "merge", configuration, mode }, []); }

  /**
   * Change the text of one object, as the `edit` command of tmsh does. A merge does not remove a member of a list.
   * Another user can change the object between the read and the merge.
   * @param {string} component Component, such as `ltm pool`.
   * @param {string|ObjectPath} name Object.
   * @param {"validate"|"apply"} mode As in `transaction`.
   * @param {function(string): (string|Promise<string>)} edit Gets the text without the default values, and gives the
   * new text.
   * @returns {Promise<boolean>} False if the text is the same. Then the device gets no change.
   * @throws {TmshError} If the read failed, or the device did not confirm the merge.
   */
  async edit(component, name, mode, edit) {
    let current;
    try {
      current = (await this.#adaptor.tmsh({ component, name, withoutDefaults: true })).text;
    } catch (error) {
      if (error instanceof TypeError) throw error;
      throw new TmshError("NotSent", error.message, { cause: error });
    }
    const text = await edit(current);
    if (text === current) return false;
    await this.merge(text, mode);
    return true;
  }

  async #change(change, commands) {
    const tokens = new Map(commands.flatMap(command => tmshTokens(command.arguments ?? []))
      .map(token => [JSON.stringify(token), token]));
    const values = [];
    try {
      const secrets = [];
      for (const token of tokens.values()) {
        const value = await resolveSecret(this.#adaptor.driver.secrets, token);
        values.push(value);
        secrets.push({ token, value: value.reveal() });
      }
      const input = { change, limit_seconds: this.#limitSeconds, secrets };
      return (await this.#adaptor._request("tmsh_change", input)).output;
    } catch (error) {
      throw error instanceof SecretError ? error : tmshError(error);
    } finally {
      for (const value of values) value.clear();
    }
  }
}

const objectClasses = new Map([
  ["virtual", VirtualServer], ["pool", Pool], ["rule", Rule], ["monitor", Monitor],
  ["dns_pool", DnsPool], ["wide_ip", WideIp],
]);

/**
 * Managed reads of one authority through one driver, the write of a secret, and tmsh. With a `CustomRestDriver`, each
 * read gives a Promise of its result.
 */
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
   * or a function of the user. With a `CustomRestDriver`, this gives a Promise.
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
   * @throws {TypeError} If the driver is not a RestDriver. This method does not accept a CustomRestDriver.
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

/** Read-only catalogue route with its path parameters. */
export class Route {
  constructor(adaptor, template, parameters) {
    this.adaptor = adaptor;
    this.template = template;
    this.parameters = Object.freeze([...parameters]);
  }

  /** Read the collection or resource. */
  get(query) { return this._inspect("GET", query); }
  /** Read the response headers. */
  head(query) { return this._inspect("HEAD", query); }
  /** Read the methods that the device advertises for this route. */
  options(query) { return this._inspect("OPTIONS", query); }

  /** Encode the request target without a connection to the device. */
  requestTarget(query) {
    return this.adaptor.client.restRequestTarget(this.template, this.parameters, query);
  }

  _inspect(method, query = {}) {
    const input = { method, ...restBinding(this.template, this.parameters, query) };
    return then(this.adaptor._request("rest_inspect", input), response => new RestResponse(response));
  }
}

/** HTTP response. `headerEntries` keeps repeated headers, and `body` is the byte array of the response. */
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
 * @typedef {object} Connection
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
 * @property {ReadonlyArray<Connection>} connections One row for each connection.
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

/** Client that sends each operation to the shared Rust library. */
export class ManagementClient {
  /** `request` must be synchronous and must return the result without its envelope. */
  constructor(request) { this._request = request; }

  /** Encode a v21 route template, path parameters and query as a request target. This opens no connection. */
  restRequestTarget(template, parameters = [], query = {}) {
    return this._request("rest_bind", restBinding(template, parameters, query));
  }

  /** Bind a driver to one configuration authority. */
  adaptor(options) { return new Adaptor(this, options); }

  /** Parse a BIG-IP address with an optional route domain and port. */
  endpoint(source) { return new Endpoint(source, this._request("endpoint_parse", source)); }

  /** Parse a list of endpoints in one request, because on Node.js each request starts a process. */
  endpoints(sources) {
    if (!sources.length) return [];
    return this._request("endpoint_parse", sources).map((fields, index) => new Endpoint(sources[index], fields));
  }

  /** Parse a monitor expression. `monitors` contains qualified object paths. */
  monitorPolicy(expression) { return monitorPolicy(this._request("monitor_policy", expression)); }

  /**
   * Read the secret map of an agent.
   * @param {string|object} source TOML text, or an object with the same fields.
   * @returns {SecretMap}
   * @throws {BindingError} If the map is not correct. The message does not repeat the text, because the text can
   * have a secret in the wrong place.
   */
  secretMap(source) { return new SecretMap(this, source); }

  /** Bind a manifest to drivers or to an isolated fixture. */
  estate(manifest, target) { return new Estate(this, manifest, target); }

  /** Plan the traffic stages of a blue/green or canary release. This changes no device. */
  planRelease(release) {
    return releasePlan(this._request("application_plan", {
      topology: manifestInput(release.topology), blue_revision: release.blueRevision ?? release.blue_revision,
      green_revision: release.greenRevision ?? release.green_revision, ingress: release.ingress, rollout: release.rollout,
    }));
  }

  /**
   * Plan a creation (no `previous`), a replacement, or a deletion (no `desired`). This opens no connection.
   * @param {object} declarations Declarations of one application, with the same settings.
   * @param {Declaration} [declarations.previous] Declaration that made the application.
   * @param {Declaration} [declarations.desired] Declaration that the plan applies.
   * @returns {DeclaredPlan}
   * @throws {BindingError} If a declaration is not valid, or the two do not make a plan.
   */
  planDeclared(declarations) { return declaredPlan(this, declarations); }

  /**
   * Compare a declaration with a response for its application that you saved. This opens no connection.
   * @param {Declaration} declaration Declaration of the application.
   * @param {object} response JSON body of the response.
   * @returns {ComparedApplication}
   * @throws {BindingError} If the declaration is not valid, or the response is not for its application.
   */
  compareDeclared(declaration, response) {
    const { application, comparison } = this._request("declared_compare", { declaration, response });
    return frozen({ application: observedApplication(application), comparison: declaredComparison(comparison) });
  }

  /**
   * Run a plan on a device in memory, with the requests and checks of a real one. This opens no connection.
   * The device accepts every declaration, so this does not prove that a BIG-IP device does the same.
   * @param {DeclaredPlan} plan Plan from `planDeclared`.
   * @param {object} [options] State of the device.
   * @param {Declaration|null} [options.current] Application on the device. The default is the previous
   * declaration of the plan.
   * @param {"refuse"|"lose_response"|null} [options.fault] `refuse` makes the device refuse the change.
   * `lose_response` makes the change and loses its response.
   * @returns {AppliedDeclaration}
   * @throws {BindingError} As `Adaptor.applyDeclared` does.
   */
  rehearseDeclared({ previous, desired }, { current = null, fault = null } = {}) {
    return appliedDeclaration(this._request("declared_rehearse", { previous, desired, current, fault }));
  }

  /**
   * Decode the JSON body of a saved rule stats response. Give the original text,
   * because `JSON.parse` loses digits of large counters.
   * @param {string} rule Qualified rule path.
   * @param {string} document Original JSON text.
   * @returns {RuleTiming} Event rows with bigint counters.
   */
  parseRuleTiming(rule, document) {
    return ruleTiming(this._request("profile_timing_decode", { rule, document }));
  }

  /** Replay captured profiler records. Counters and raw times are bigint, so that no digits are lost. */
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

  /** Decode bytecode and link instructions to source ranges and branch targets. */
  disassemble(bytecode) {
    const encoded = this._request("profile_disassemble", {
      code_hex: hex(bytecode.code), source_hex: hex(bytecode.source),
      command_count: bytecode.commandCount, command_map_hex: hex(bytecode.commandMap),
      command_map_offsets: bytecode.commandMapOffsets, literal_hex: bytecode.literals?.map(hex),
    });
    return new DecodedBytecode(encoded);
  }
}

/** Identity of a planned object in one authority. */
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

  /**
   * Qualified path, or null when the authority gives an unqualified name.
   * @type {ObjectPath|null}
   */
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

/** Manifest bound to connected drivers or to an isolated fixture. */
export class Estate {
  constructor(client, manifest, target = {}) {
    this.client = client;
    this.manifest = manifest;
    this.target = target;
  }

  _input() {
    const { drivers, observed, reject, failVerification, rollbackAfterApply, blockDrain, agents } = this.target;
    if (Object.values(drivers ?? {}).some(driver => typeof driver._invoke === "function")) {
      throw new TypeError("an estate needs drivers of the library");
    }
    return drivers === undefined ? {
      manifest: manifestInput(this.manifest), observed, reject, fail_verification: failVerification,
      rollback_after_apply: rollbackAfterApply, block_drain: blockDrain, agents,
    } : {
      manifest: manifestInput(this.manifest), drivers: Object.fromEntries(
        Object.entries(drivers).map(([authority, driver]) => [authority, settingsOf(driver)]),
      ),
    };
  }

  /**
   * Find the secrets that the agent of each authority must supply. This opens no connection. Before a deployment,
   * use `SecretAgent.check` for each of them.
   * @returns {Map<string, SecretToken[]>} Secrets, by the name of the authority.
   */
  secrets() {
    const found = this.client._request("estate_secrets", { manifest: manifestInput(this.manifest) });
    return new Map(Object.entries(found).map(([authority, tokens]) =>
      [authority, tokens.map(({ secret, ...options }) => new SecretToken(secret, options))]));
  }

  /** Compare the manifest with the observations. `diagnostics` contains the reads that failed. */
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

  /** Report if the deployment can start, and the reason for each blocker. */
  check() {
    const { ready, blockers } = this.client._request(
      this.target.drivers === undefined ? "estate_check_fixture" : "estate_check_deployment", this._input(),
    );
    return {
      ready, blockers: blockers.map(({ id, reason }) => ({ id: id === null ? null : new EstateObjectId(id), reason })),
    };
  }

  /**
   * Deploy to an isolated fixture. With connected drivers, the call fails with code
   * `deployment_blocked`, because an estate does not write to a device.
   */
  deploy() {
    return deploymentOutcome(this.client._request(
      this.target.drivers === undefined ? "estate_deploy_fixture" : "estate_deploy", this._input(),
    ));
  }

  /** Apply and compensate against an isolated fixture. Connected drivers cause a TypeError. */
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

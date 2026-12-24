// SPDX-License-Identifier: MIT

// The drivers of the library over a connection, for Adaptor.open. The REST and tmsh drivers also have raw operations,
// which need no adaptor. The package exports them through transport/index.mjs and sync/index.mjs.

import { overDriver } from "../adaptor/drivers.mjs";
import { declaredComparison, declaredPath, observedApplication } from "../driver/declared.mjs";
import { Route } from "../driver/rest.mjs";
import { TmshWriter, readTmsh } from "../driver/tmsh.mjs";
import { frozen, optionsOf, then } from "../internal.mjs";
import { ObjectPath } from "../model/_values.mjs";
import { RuleTiming, connectionTable } from "../profile/profile.mjs";
import { SecretToken } from "../secret/secret.mjs";
import { Connection } from "./connection.mjs";
import { connectDriver, connectionOf } from "./options.mjs";
import { argumentError, rangeError } from "../adaptor/errors.mjs";

const inspectSymbol = Symbol.for("nodejs.util.inspect.custom");

/** What a driver shows in `console.log` and `JSON.stringify`. */
class Driver {
  constructor(kind, connection, { tmui = null, asm = null, shell = null, format = null, passphrase = null } = {}) {
    if (!(connection instanceof Connection)) throw argumentError(`a ${new.target.name} takes a Connection`);
    if (tmui !== null && !(tmui instanceof TmuiDriver)) throw argumentError("the tmui option is a TmuiDriver");
    if (asm !== null && !(asm instanceof Connection)) throw argumentError("the asm option is a Connection");
    if (shell !== null && !(shell instanceof Connection)) throw argumentError("the shell option is a Connection");
    if (format !== null && typeof format !== "string") throw argumentError("the format option is a string");
    if (passphrase !== null && !(passphrase instanceof SecretToken)) {
      throw argumentError("the passphrase option is a SecretToken");
    }
    connectDriver(this, { kind, connection, tmui, asm, shell, format, passphrase });
  }

  /** @type {Connection} */
  get connection() { return connectionOf(this).connection; }

  toJSON() {
    const { kind, connection, format } = connectionOf(this);
    return { kind, connection: connection.toJSON(), ...(format && { format }) };
  }

  [inspectSymbol](depth, options, inspect) { return `${this.constructor.name} ${inspect(this.toJSON(), options)}`; }
}

/** The tmui driver over an HTTPS connection, for the `tmui` option of a `RestDriver` or a `TmshDriver`. */
export class TmuiDriver extends Driver {
  /** @param {Connection} connection HTTPS connection. */
  constructor(connection) { super("tmui", connection); }
}

/** The tmctl statistics driver over a shell connection. */
export class TmctlDriver extends Driver {
  /** @param {Connection} connection Shell connection. */
  constructor(connection) { super("tmctl", connection); }
}

/** Read-only driver of an archive (UCS, SCF or QKView) over a `Connection.file` or a `Connection.bytes`. */
export class ArchiveDriver extends Driver {
  /**
   * @param {Connection} connection Connection to the file or to the bytes.
   * @param {object} [options] Settings.
   * @param {"scf"|"ucs"|"qkview"} [options.format] Expected format. Without it, the driver infers the format.
   * @param {SecretToken} [options.passphrase] Passphrase of an encrypted UCS. The resolver in `secrets` gives its
   * value for each read that needs it.
   */
  constructor(connection, options) {
    super("archive", connection, optionsOf(options, ["format", "passphrase"]));
  }
}

/**
 * The iControl REST driver.
 *
 * A program can also use the driver without an adaptor. Each such method takes `credentials`, a function
 * that gives the password of the account, `secrets` and `signal`. It rejects with a `BigipError` if a request fails or
 * the device changes during the read.
 * @example
 * const driver = new RestDriver(Connection.https("bigip.example:443", "admin"));
 * const credentials = (authority, account) => vault.password(authority, account);
 * const response = await driver.route("/mgmt/tm/sys/version").get({}, { credentials });
 */
export class RestDriver extends Driver {
  /**
   * @param {Connection} connection Connection that carries iControl REST.
   * @param {object} [options] Settings.
   * @param {TmuiDriver|null} [options.tmui] The tmui driver of the same device, for the items that only the
   * Configuration utility writes.
   */
  constructor(connection, options) { super("rest", connection, optionsOf(options, ["tmui"])); }

  /**
   * A catalogued route. No I/O until a read.
   * @param {string} template Route template of the catalogue.
   * @param {...string} parameters Path parameters in the order of the template. Do not escape them.
   * @returns {Route}
   */
  route(template, ...parameters) { return new Route(this, template, parameters, this._sync); }

  /**
   * Read the event counters of an iRule. All the counters come from one device.
   * @param {string|ObjectPath} rule Path of the iRule.
   * @param {object} [options] Settings.
   * @param {CredentialsFunction} [options.credentials] Gives the password of the account.
   * @param {SecretSource} [options.secrets] Resolver of secrets.
   * @param {AbortSignal} [options.signal] Stops the wait.
   * @returns {Promise<TimingSample>}
   */
  sampleRuleTiming(rule, options) {
    return then(this.#raw("profile_timing_sample", { rule: String(rule) }, options),
      ({ device, timing }) => ({ device, timing: new RuleTiming(timing) }));
  }

  /**
   * Read the two legs of each connection to a listener port.
   * @param {number} listenerPort Listener port from 0 to 65535.
   * @param {object} [options] Settings.
   * @param {CredentialsFunction} [options.credentials] Gives the password of the account.
   * @param {SecretSource} [options.secrets] Resolver of secrets.
   * @param {AbortSignal} [options.signal] Stops the wait.
   * @returns {Promise<ConnectionSample>} Counters and the device identity, which is the same before and after the read.
   */
  sampleConnections(listenerPort, options) {
    if (!Number.isInteger(listenerPort) || listenerPort < 0 || listenerPort > 65535) {
      throw rangeError("listenerPort must be an integer from 0 to 65535");
    }
    return then(this.#raw("connection_sample", { listener_port: listenerPort }, options),
      ({ device, table }) => Object.freeze({ device: Object.freeze(device), table: connectionTable(table) }));
  }

  /**
   * Read the path of each application of the Declarative API.
   * @param {object} [options] Settings.
   * @param {CredentialsFunction} [options.credentials] Gives the password of the account.
   * @param {SecretSource} [options.secrets] Resolver of secrets.
   * @param {AbortSignal} [options.signal] Stops the wait.
   * @returns {Promise<DeclaredApplications>}
   */
  declaredApplications(options) {
    return then(this.#raw("declared_applications", {}, options), ({ device, applications }) =>
      frozen({ device, applications: applications.map(path => new ObjectPath(path)) }));
  }

  /**
   * Read an application as it is now.
   * @param {string|ObjectPath} application Path of the application, such as `/Common/shop`.
   * @param {object} [options] Settings.
   * @param {CredentialsFunction} [options.credentials] Gives the password of the account.
   * @param {SecretSource} [options.secrets] Resolver of secrets.
   * @param {AbortSignal} [options.signal] Stops the wait.
   * @returns {Promise<DeclaredApplicationRead>}
   * @throws {TypeError} If the path is not valid.
   */
  declaredApplication(application, options) {
    return then(this.#raw("declared_application", { application: String(declaredPath(application)) }, options), read =>
      frozen({ device: read.device, application: observedApplication(read.application) }));
  }

  /**
   * Find what prevents a plan on this device. This changes nothing.
   * @param {DeclaredPlan} plan Plan from `Declaration.plan`.
   * @param {object} [options] Settings.
   * @param {CredentialsFunction} [options.credentials] Gives the password of the account.
   * @param {SecretSource} [options.secrets] Resolver of secrets.
   * @param {AbortSignal} [options.signal] Stops the wait.
   * @returns {Promise<DeclaredCheck>}
   */
  checkDeclared({ previous, desired }, options) {
    return then(this.#raw("declared_check", { previous, desired }, options), check => frozen({
      device: check.device, ready: check.ready, comparison: declaredComparison(check.comparison),
      blockers: check.blockers.map(({ reason, message, partition = null, resource = null }) =>
        ({ reason, message, partition, resource })),
    }));
  }

  get _sync() { return false; }

  #raw(operation, input, options) { return overDriver(this, operation, input, options, this._sync); }
}

/**
 * The tmsh driver over a `Connection.ssh` or a `Connection.shellOverRest`.
 *
 * A program can also use the driver without an adaptor: `read` reads any component, and `writer` changes the device.
 * The options are as for a `RestDriver`. Only SSH can write a secret with `writer`.
 */
export class TmshDriver extends Driver {
  /**
   * @param {Connection} connection Shell connection.
   * @param {object} [options] Settings.
   * @param {TmuiDriver|null} [options.tmui] As for `RestDriver`.
   * @param {Connection|null} [options.asm] Carrier of the `/mgmt/tm/asm` routes, such as `Connection.asmShell(shell)`.
   * @param {Connection|null} [options.shell] Shell of the same device, for ZoneRunner.
   */
  constructor(connection, options) { super("tmsh", connection, optionsOf(options, ["tmui", "asm", "shell"])); }

  /**
   * Read any component of tmsh: its configuration, its state or its manual page.
   * @param {TmshQuery} query What to read.
   * @param {object} [options] Settings.
   * @param {CredentialsFunction} [options.credentials] Gives the password of the account.
   * @param {SecretSource} [options.secrets] Resolver of secrets.
   * @param {AbortSignal} [options.signal] Stops the wait.
   * @returns {Promise<TmshOutput>}
   * @throws {TypeError} If a field of the query is not correct.
   * @throws {BigipError} If the query is not valid, or tmsh refuses it.
   */
  read(query, options) { return readTmsh(this, query, options, this._sync); }

  /**
   * Make a writer that changes the device through tmsh. No I/O.
   * @param {object} [options] Settings.
   * @param {number} [options.limitMs=30000] Longest time in milliseconds for one change. Over iControl REST, a request also has the
   * limit of its connection.
   * @param {CredentialsFunction} [options.credentials] Gives the password of the account.
   * @param {SecretSource} [options.secrets] Resolver of each `SecretToken`.
   * @returns {TmshWriter}
   */
  writer(options) { return new TmshWriter(this, options, this._sync); }

  get _sync() { return false; }
}

// SPDX-License-Identifier: MIT

// The drivers of the library. The package does not export this module, so that only the other modules
// of the package can read the settings of a driver.
//
// A driver has one of two forms. A driver over a `Connection` is for `Adaptor.open`. A driver with settings is for
// the bridge, through `createClient()`.

import { SecretToken } from "../secret/secret.mjs";
import { Connection } from "./connection.mjs";

// The settings of each driver of the library, which hold its password or passphrase. A property would let
// `console.log` and `JSON.stringify` show them, also through each object that holds the driver.
export const driverSettings = new WeakMap();
// The connection and the options of each driver over a Connection: `{ kind, connection, tmui, asm, shell, format,
// passphrase }`.
const connected = new WeakMap();
const inspectSymbol = Symbol.for("nodejs.util.inspect.custom");

/** The settings that the bridge gets for a driver of the library. */
export function settingsOf(driver) {
  const settings = driverSettings.get(driver);
  if (settings === undefined) {
    throw new TypeError(connected.has(driver)
      ? "a driver over a Connection is for Adaptor.open: createClient() takes a driver with settings"
      : "expected a driver of the library");
  }
  return settings;
}

/** The connection and the options of a driver over a Connection, or undefined. */
export function connectionOf(driver) { return connected.get(driver); }

function connect(driver, kind, connection, options = {}) {
  const { tmui = null, asm = null, shell = null, format = null, passphrase = null } = options;
  if (tmui !== null && !(tmui instanceof TmuiDriver)) throw new TypeError("the tmui option is a TmuiDriver");
  if (asm !== null && !(asm instanceof Connection)) throw new TypeError("the asm option is a Connection");
  if (shell !== null && !(shell instanceof Connection)) throw new TypeError("the shell option is a Connection");
  if (format !== null && typeof format !== "string") throw new TypeError("the format option is a string");
  if (passphrase !== null && !(passphrase instanceof SecretToken)) {
    throw new TypeError("the passphrase option is a SecretToken");
  }
  connected.set(driver, Object.freeze({ kind, connection, tmui, asm, shell, format, passphrase }));
}

/** What a driver shows in `console.log` and `JSON.stringify`: never a password or a passphrase. */
function shownSettings(driver) {
  const over = connected.get(driver);
  if (over !== undefined) {
    return { kind: over.kind, connection: over.connection.toJSON(), ...(over.format && { format: over.format }) };
  }
  const { kind, host, port, path, format, tmsh } = settingsOf(driver);
  return Object.fromEntries(Object.entries({ kind, host, port, path, format, tmsh })
    .filter(([, value]) => value !== undefined));
}

/** The tmui driver over an HTTPS connection, for the `tmui` option of a `RestDriver` or a `TmshDriver`. */
export class TmuiDriver {
  constructor(connection) {
    if (!(connection instanceof Connection)) throw new TypeError("a TmuiDriver takes a Connection");
    connect(this, "tmui", connection);
  }

  /** @type {Connection} */
  get connection() { return connected.get(this).connection; }

  toJSON() { return shownSettings(this); }
  [inspectSymbol](depth, options, inspect) { return `TmuiDriver ${inspect(shownSettings(this), options)}`; }
}

/** The tmctl statistics driver over a shell connection, for `Adaptor.open`. */
export class TmctlDriver {
  constructor(connection) {
    if (!(connection instanceof Connection)) throw new TypeError("a TmctlDriver takes a Connection");
    connect(this, "tmctl", connection);
  }

  /** @type {Connection} */
  get connection() { return connected.get(this).connection; }

  toJSON() { return shownSettings(this); }
  [inspectSymbol](depth, options, inspect) { return `TmctlDriver ${inspect(shownSettings(this), options)}`; }
}

/**
 * Read-only driver of an archive (UCS, SCF or QKView). `new ArchiveDriver(connection, { format, passphrase })` reads a
 * `Connection.file` or a `Connection.bytes` for `Adaptor.open`. Without a format the driver infers one. The passphrase
 * is a `SecretToken`, and the resolver of the providers gives its value for each read of an encrypted UCS.
 * `new ArchiveDriver(path, { format, passphrase })` is for the bridge: the default format is `scf`, and the
 * passphrase is the text that decrypts a UCS.
 */
export class ArchiveDriver {
  constructor(path, options = {}) {
    if (path instanceof Connection) {
      connect(this, "archive", path, { format: options.format, passphrase: options.passphrase });
      return;
    }
    const { format = "scf", passphrase } = options;
    driverSettings.set(this, Object.freeze({
      kind: "archive", path, format, ...(passphrase === undefined ? {} : { passphrase }),
    }));
  }

  /**
   * The connection, or null for a driver with settings.
   * @type {Connection|null}
   */
  get connection() { return connected.get(this)?.connection ?? null; }

  toJSON() { return shownSettings(this); }
  [inspectSymbol](depth, options, inspect) { return `ArchiveDriver ${inspect(shownSettings(this), options)}`; }
}

/**
 * The iControl REST driver. `new RestDriver(connection, { tmui })` is for `Adaptor.open`: the `tmui` option is a
 * `TmuiDriver` of the same device, for the items that only the Configuration utility writes.
 * `new RestDriver({ host, username, password, ... })` is for the bridge: the defaults are port 443, TLS verification
 * and a timeout of 30 seconds, and `secrets` is the resolver for tmsh writer commands.
 */
export class RestDriver {
  #secrets = null;

  constructor(connection, options) {
    if (connection instanceof Connection) {
      connect(this, "rest", connection, { tmui: options?.tmui ?? null });
      return;
    }
    const { host, username, password, port, verifyTLS = true, timeoutSeconds, secrets = null } = connection;
    driverSettings.set(this, Object.freeze({
      kind: "rest", host, username, password, port, verify_tls: verifyTLS, timeout_seconds: timeoutSeconds,
    }));
    this.#secrets = secrets;
  }

  /**
   * The connection, or null for a driver with settings.
   * @type {Connection|null}
   */
  get connection() { return connected.get(this)?.connection ?? null; }

  toJSON() { return shownSettings(this); }
  [inspectSymbol](depth, options, inspect) { return `RestDriver ${inspect(shownSettings(this), options)}`; }

  /**
   * Resolver that gets the value of a token. `console.log` does not show it.
   * @type {SecretSource|null}
   */
  get secrets() { return this.#secrets; }
}

/**
 * The tmsh driver. `new TmshDriver(connection, { tmui, asm, shell })` is for `Adaptor.open`: `tmui` is a `TmuiDriver`,
 * `asm` a carrier of the `/mgmt/tm/asm` routes such as `Connection.asmShell(shell)`, and `shell` a shell of the same
 * device, for ZoneRunner. `TmshDriver.overSSH` and `TmshDriver.overREST` are for the bridge. Only SSH can write a
 * secret there.
 */
export class TmshDriver {
  #secrets = null;

  static overSSH({ host, username, password, port, knownHosts, secrets }) {
    return new TmshDriver({ kind: "ssh", host, username, password, port, known_hosts: knownHosts }, secrets);
  }

  /**
   * Run tmsh over HTTPS, for the bridge.
   * @param {RestDriver} driver HTTPS connection settings.
   * @returns {TmshDriver}
   */
  static overREST(driver) {
    if (!(driver instanceof RestDriver)) throw new TypeError("expected a direct REST driver");
    return new TmshDriver({ ...settingsOf(driver), tmsh: true }, driver.secrets);
  }

  constructor(connection, options = null) {
    if (connection instanceof Connection) {
      connect(this, "tmsh", connection, { tmui: options?.tmui, asm: options?.asm, shell: options?.shell });
      return;
    }
    driverSettings.set(this, Object.freeze({ ...connection }));
    this.#secrets = options;
  }

  /**
   * The connection, or null for a driver with settings.
   * @type {Connection|null}
   */
  get connection() { return connected.get(this)?.connection ?? null; }

  toJSON() { return shownSettings(this); }
  [inspectSymbol](depth, options, inspect) { return `TmshDriver ${inspect(shownSettings(this), options)}`; }

  /**
   * Resolver that gets the value of a token. `console.log` does not show it.
   * @type {SecretSource|null}
   */
  get secrets() { return this.#secrets; }
}

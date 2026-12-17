// SPDX-License-Identifier: MIT

// The drivers of the library. The package does not export this module, so that only the other modules
// of the package can read the settings of a driver.

// The settings of each driver of the library, which hold its password or passphrase. A property would let
// `console.log` and `JSON.stringify` show them, also through each object that holds the driver.
export const driverSettings = new WeakMap();
const inspectSymbol = Symbol.for("nodejs.util.inspect.custom");

/** The settings that the bridge gets for a driver of the library. */
export function settingsOf(driver) {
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

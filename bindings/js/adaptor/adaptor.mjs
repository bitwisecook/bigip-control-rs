// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The adaptor. The package exports it through adaptor/index.mjs.

import { asyncDispose } from "./call.mjs";
import { OpenAdaptor } from "./open-adaptor.mjs";
import { argumentError } from "./errors.mjs";

/**
 * A driver over a connection accepted by the adaptor.
 * @typedef {ArchiveDriver|RestDriver|TmctlDriver|TmshDriver} AdaptorDriver
 */

/**
 * Drivers keyed by authority in an object or a map.
 * @typedef {Object.<string, (AdaptorDriver|AdaptorDriver[])>|Map.<string, (AdaptorDriver|AdaptorDriver[])>} Drivers
 */

/**
 * Gives the password of an account of an authority: text, a `Uint8Array` or a `SecretValue`, or null if it does not
 * have it.
 * @callback CredentialsFunction
 * @param {string} authority Authority of the device.
 * @param {string} account Account.
 * @returns {(string|Uint8Array|SecretValue|null|Promise<(string|Uint8Array|SecretValue|null)>)}
 */

/**
 * The adaptor. `Adaptor.open(drivers)` opens it, and `adaptor.device(authority)` gives a device, which loads views
 * and makes transactions. Each call that does I/O gives a Promise and takes `{ signal }`.
 */
export class Adaptor {
  #open;

  constructor(token) {
    if (!(token instanceof OpenAdaptor)) throw argumentError("use Adaptor.open(drivers)");
    this.#open = token;
    Object.freeze(this);
  }

  /**
   * Opens an adaptor for drivers keyed by authority. A list is the order of the drivers of that authority: a read uses
   * the next driver only when the one before it did not send.
   * @param {Drivers} drivers One driver or a live list for each authority. A live list
   * can include tmctl for statistics alongside its REST and tmsh configuration drivers.
   * @param {object} [options] Settings.
   * @param {string} [options.journal] Directory of a durable journal. Without it, the journal ends with the process.
   * @param {CredentialsFunction} [options.credentials] Gives the password of an account. The driver calls it at each
   * login, so a rotation needs no new connection. Null fails the login.
   * @param {SecretSource} [options.secrets] Resolver of secrets. The driver calls it just before the send.
   * @param {AbortSignal} [options.signal] Stops the wait.
   * @returns {Promise<Adaptor>}
   */
  static async open(drivers, options) {
    return new Adaptor(new OpenAdaptor(await OpenAdaptor.open(drivers, options, false), false));
  }

  /** The device of an authority. No I/O. */
  device(authority) { return this.#open.device(authority); }

  /** Finds a run by its ID, from this or another process. */
  async run(id, options) { return this.#open.run(id, options); }

  /**
   * Finds the run of a request ID that a program gave to a transaction, or null. It reads only the journal, and it
   * compares nothing else. `tx.findRun()` also compares the change.
   */
  async runForRequest(requestId, options) { return this.#open.runForRequest(requestId, options); }

  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  async recover(options) { return this.#open.recover(options); }

  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  async close() { this.#open.close(); }

  async [asyncDispose]() { await this.close(); }
}

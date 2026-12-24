// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The sync entry, for Node.js scripts: the names of the main entry, with sync results. Each call that does I/O
// waits on the thread of the caller, and takes `{ timeout }` in milliseconds: the limit of its call of the library.
// It accepts only sync exchanges, resolvers and credentials functions, and runs them on that thread while it waits.

import "../adaptor/native.mjs";
import { dispose } from "../adaptor/call.mjs";
import { OpenAdaptor } from "../adaptor/open-adaptor.mjs";
import * as drivers from "../transport/transport.mjs";
import { argumentError } from "../adaptor/errors.mjs";

export { Claim } from "../adaptor/claim.mjs";
export { Device } from "../adaptor/device.mjs";
export { FixtureDevice } from "../adaptor/fixture.mjs";
export { Key } from "../adaptor/key.mjs";
export { Run } from "../adaptor/run.mjs";
export { Draft, Pending, Prepared, Transaction } from "../adaptor/transaction.mjs";
export { ObservedObject, View } from "../adaptor/view.mjs";
export {
  BigipError, CancelledError, ConflictError, DeadlineError, DeniedError, ExhaustedError, InDoubtError,
  IntegrityError, InternalError, InvalidError, InvalidRangeError, LostRaceError, MissingInputError, NotFoundError, NotLoadedError,
  PartialError, RefusedError, StaleError, UnauthenticatedError, UnavailableError, UnknownBigipError,
  UnsupportedError, WaitTimeoutError,
  isBigipError, isRetryable,
} from "../adaptor/errors.mjs";
export { SecretToken } from "../secret/secret.mjs";
export { defineWorkload } from "../workload/index.mjs";
export { Connection } from "../transport/connection.mjs";
export { ArchiveDriver, TmctlDriver, TmuiDriver } from "../transport/transport.mjs";

/** The iControl REST driver of the sync entry. Its raw operations wait, and take `{ credentials, secrets, timeout }`. */
export class RestDriver extends drivers.RestDriver {
  get _sync() { return true; }
}

/** The tmsh driver of the sync entry. `read` and the methods of `writer` wait. */
export class TmshDriver extends drivers.TmshDriver {
  get _sync() { return true; }
}

/**
 * The adaptor of the sync entry. `Adaptor.open(drivers)` opens it, and `adaptor.device(authority)` gives a device.
 * Each call that does I/O waits, and a limit of `timeout` milliseconds ends only the wait.
 */
export class Adaptor {
  #open;

  constructor(token) {
    if (!(token instanceof OpenAdaptor)) throw argumentError("use Adaptor.open(drivers)");
    this.#open = token;
    Object.freeze(this);
  }

  /**
   * Opens an adaptor for drivers keyed by authority. A list is the order of the drivers of that authority.
   * @param {Record<string, Driver|Driver[]>|Map<string, Driver|Driver[]>} drivers A `RestDriver`, a `TmshDriver` or an
   * `ArchiveDriver` over a `Connection`, or a list of REST and tmsh drivers, for each authority.
   * @param {object} [options] Settings.
   * @param {string} [options.journal] Directory of a durable journal. Without it, the journal ends with the process.
   * @param {Function} [options.credentials] Gives the password of an account, at each login.
   * @param {Function|object} [options.secrets] Resolver of secrets.
   * @param {number} [options.timeout] Limit of the wait in milliseconds.
   * @returns {Adaptor}
   * @throws {UnsupportedError} With the code `bigip.call.async-in-sync` for an async exchange, resolver or credentials
   * function.
   */
  static open(drivers, options) {
    return new Adaptor(new OpenAdaptor(OpenAdaptor.open(drivers, options, true), true));
  }

  /** The device of an authority. No I/O. */
  device(authority) { return this.#open.device(authority); }
  /** Finds a run by its ID, from this or another process. */
  run(id, options) { return this.#open.run(id, options); }
  /** Finds the run of a request ID, or null. It compares nothing else, and `tx.findRun()` also compares the change. */
  runForRequest(requestId, options) { return this.#open.runForRequest(requestId, options); }
  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  recover(options) { return this.#open.recover(options); }
  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  close() { this.#open.close(); }
  [dispose]() { this.close(); }
}

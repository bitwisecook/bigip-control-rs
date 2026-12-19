// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The sync entry, for Node.js scripts: the names of the main entry, with sync results. Each call that does I/O
// waits on the thread of the caller, and takes `{ timeout }` in milliseconds: the limit of its call of the library.
// It accepts only sync drivers and resolvers, and runs them on that thread while it waits.

import "../adaptor/native.mjs";
import { dispose } from "../adaptor/call.mjs";
import { OpenAdaptor } from "../adaptor/open-adaptor.mjs";

export { Claim } from "../adaptor/claim.mjs";
export { Device } from "../adaptor/device.mjs";
export { FixtureDevice } from "../adaptor/fixture.mjs";
export { Key } from "../adaptor/key.mjs";
export { Preview } from "../adaptor/preview.mjs";
export { Profile } from "../adaptor/profile.mjs";
export { Providers } from "../adaptor/providers.mjs";
export { Outcome, Run } from "../adaptor/run.mjs";
export { Pending, Prepared, Transaction } from "../adaptor/transaction.mjs";
export { ObservedObject, View } from "../adaptor/view.mjs";
export {
  BigipError, CancelledError, ConflictError, DeadlineError, DeniedError, ExhaustedError, InDoubtError,
  IntegrityError, InternalError, InvalidError, InvalidRangeError, LostRaceError, MissingInputError, NotFoundError, NotLoadedError,
  PartialError, RefusedError, StaleError, UnauthenticatedError, UnavailableError, UnsupportedError, WaitTimeoutError,
  isBigipError, isRetryable,
} from "../adaptor/errors.mjs";
export { SecretToken } from "../secret/secret.mjs";

/**
 * The adaptor of the sync entry. `Adaptor.open(profiles)` opens it, and `adaptor.device(authority)` gives a device.
 * Each call that does I/O waits, and a limit of `timeout` milliseconds ends only the wait.
 */
export class Adaptor {
  #open;

  constructor(token) {
    if (!(token instanceof OpenAdaptor)) throw new TypeError("use Adaptor.open(profiles)");
    this.#open = token;
    Object.freeze(this);
  }

  /**
   * Opens an adaptor for profiles keyed by authority.
   * @param {Record<string, Profile>|Map<string, Profile>} profiles How to reach each device.
   * @param {object} [options] Settings.
   * @param {Providers} [options.providers] The journal and the resolver of secrets.
   * @param {number} [options.timeout] Limit of the wait in milliseconds.
   * @returns {Adaptor}
   * @throws {UnsupportedError} With the code `bigip.call.async-in-sync` for an async driver or resolver.
   */
  static open(profiles, { providers = null, timeout } = {}) {
    return new Adaptor(new OpenAdaptor(OpenAdaptor.open(profiles, { providers, timeout }, true), true));
  }

  /** The device of an authority. No I/O. */
  device(authority) { return this.#open.device(authority); }
  /** Finds a run by its ID, from this or another process. */
  run(id, options) { return this.#open.run(id, options); }
  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  recover(options) { return this.#open.recover(options); }
  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  close() { this.#open.close(); }
  [dispose]() { this.close(); }
}

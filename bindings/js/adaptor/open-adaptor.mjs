// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The state of an open adaptor, which the Adaptor class of each entry holds.

import { io, native, unwrap } from "./call.mjs";
import { Device } from "./device.mjs";
import { nativeDrivers, nativeProviders } from "./drivers.mjs";
import { bindingError } from "./errors.mjs";
import { keyBrand } from "./key.mjs";
import { Run, status } from "./run.mjs";

/** The state of an open adaptor, for the Adaptor class of each form. */
export class OpenAdaptor {
  #handle;
  #sync;
  #closed = false;

  constructor(handle, sync) {
    this.#handle = handle;
    this.#sync = sync;
  }

  /** Opens an adaptor. Drivers are keyed by authority, in an object or a Map. */
  static open(drivers, options, sync = false) {
    const providers = options?.providers ?? null;
    const list = nativeDrivers(drivers, sync);
    const [resolver, credentials] = nativeProviders(providers, sync);
    return io(sync, options, (form, call) =>
      native().adaptorOpen(form, call, list, providers?._journal ?? null, resolver, credentials),
    ["providers"]);
  }

  /** The device of an authority. No I/O. */
  device(authority) {
    this.#check();
    return new Device(keyBrand, unwrap(native().adaptorDevice(this.#handle, String(authority))), String(authority),
      this.#sync);
  }

  /** Finds a run by its ID, from this or another process. */
  run(id, options) {
    this.#check();
    const run = raw => new Run(keyBrand, raw, this.#sync);
    const result = io(this.#sync, options, (sync, call) => native().adaptorRun(sync, call, this.#handle,
      String(id)));
    return this.#sync ? run(result) : result.then(run);
  }

  /** Finds the run of a request ID, or null. It compares nothing else, and `tx.findRun()` also compares the change. */
  runForRequest(requestId, options) {
    this.#check();
    const run = raw => new Run(keyBrand, raw, this.#sync);
    const none = error => {
      if (error.code === "bigip.run.not-found") return null;
      throw error;
    };
    const find = () => io(this.#sync, options, (sync, call) =>
      native().adaptorRunForRequest(sync, call, this.#handle, String(requestId)));
    if (!this.#sync) return find().then(run).catch(none);
    try {
      return run(find());
    } catch (error) {
      return none(error);
    }
  }

  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  recover(options) {
    this.#check();
    const statuses = list => Object.freeze(list.map(status));
    const result = io(this.#sync, options, (sync, call) => native().adaptorRecover(sync, call, this.#handle));
    return this.#sync ? statuses(result) : result.then(statuses);
  }

  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  close() {
    if (!this.#closed) {
      this.#closed = true;
      native().close(this.#handle);
    }
  }

  #check() {
    if (this.#closed) throw bindingError("invalid", "bigip.adaptor.closed", "the adaptor is closed");
  }
}

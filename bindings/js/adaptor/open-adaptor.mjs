// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The state of an open adaptor, which the Adaptor class of each entry holds.

import { asyncInSync, host, io, isAsyncFunction, native, unwrap } from "./call.mjs";
import { Device } from "./device.mjs";
import { nativeDrivers } from "./drivers.mjs";
import { bindingError } from "./errors.mjs";
import { keyBrand } from "./key.mjs";
import { Providers } from "./providers.mjs";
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
  static open(drivers, { providers = null, signal, timeout } = {}, sync = false) {
    const list = nativeDrivers(drivers, sync);
    if (providers !== null && !(providers instanceof Providers)) throw new TypeError("expected Providers");
    let resolver = providers?._secrets ?? null;
    if (resolver !== null) {
      const resolve = typeof resolver === "function" ? resolver : resolver.resolve.bind(resolver);
      if (sync && isAsyncFunction(typeof resolver === "function" ? resolver : resolver.resolve)) {
        throw asyncInSync("resolver");
      }
      resolver = host?.resolver(resolve, sync) ?? null;
    }
    let credentials = providers?._credentials ?? null;
    if (credentials !== null) {
      if (sync && isAsyncFunction(credentials)) throw asyncInSync("credentials function");
      credentials = host?.credentials(credentials, sync) ?? null;
    }
    const journal = providers?._journal ?? null;
    return io(sync, { signal, timeout }, (form, call) =>
      native().adaptorOpen(form, call, list, journal, resolver, credentials));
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

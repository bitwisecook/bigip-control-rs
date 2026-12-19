// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The state of an open adaptor, which the Adaptor class of each entry holds.

import { asyncInSync, host, io, isAsyncFunction, native, unwrap } from "./call.mjs";
import { Device } from "./device.mjs";
import { bindingError } from "./errors.mjs";
import { keyBrand } from "./key.mjs";
import { Profile, nativeProfile } from "./profile.mjs";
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

  /** Opens an adaptor. Profiles are keyed by authority, in an object or a Map. */
  static open(profiles, { providers = null, signal, timeout } = {}, sync = false) {
    const entries = profiles instanceof Map ? [...profiles] : Object.entries(profiles ?? {});
    const list = entries.map(([authority, profile]) => {
      if (!(profile instanceof Profile)) {
        throw new TypeError("a profile comes from Profile.rest, Profile.tmsh, Profile.ordered or Profile.archive");
      }
      return [authority, ...nativeProfile(profile, sync)];
    });
    if (providers !== null && !(providers instanceof Providers)) throw new TypeError("expected Providers");
    let resolver = providers?._secrets ?? null;
    if (resolver !== null) {
      const resolve = typeof resolver === "function" ? resolver : resolver.resolve.bind(resolver);
      if (sync && isAsyncFunction(typeof resolver === "function" ? resolver : resolver.resolve)) {
        throw asyncInSync("resolver");
      }
      resolver = host?.resolver(resolve, sync) ?? null;
    }
    const journal = providers?._journal ?? null;
    return io(sync, { signal, timeout }, (form, call) =>
      native().adaptorOpen(form, call, list, journal, resolver));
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

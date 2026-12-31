// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The adaptor of the sync entry.

import { OPEN_NAMES, Opened, noRun } from "../adaptor/adaptor.mjs";
import { block, native, unwrap } from "../adaptor/call.mjs";
import { nativeDrivers, nativeSettings } from "../adaptor/drivers.mjs";
import { statusesOf } from "../adaptor/run.mjs";
import type { RunStatus, SyncOptions } from "../adaptor/run.mjs";
import { made, onlyLibrary } from "../internal.mjs";
import { SyncConnectedEstate } from "../adaptor/association.mjs";
import { deviceOf } from "./device.mjs";
import type { Device } from "./device.mjs";
import type { Drivers, SyncDriverOptions } from "./drivers.mjs";
import { runOf } from "./run.mjs";
import type { Run } from "./run.mjs";

/** Options of `Adaptor.open`. */
export interface SyncAdaptorOptions extends SyncDriverOptions {
  /** Directory of a durable journal. Without it, the journal is in memory and ends with the process. */
  journal?: string | null | undefined;
}

/**
 * The adaptor of the sync entry. `Adaptor.open(drivers)` opens it, and `adaptor.device(authority)` gives a device.
 * Each call that does I/O waits, and a limit of `timeout` milliseconds ends only the wait.
 */
export class Adaptor implements Disposable {
  readonly #open: Opened;

  private constructor(token: typeof made, open: Opened) {
    onlyLibrary(token, "use Adaptor.open(drivers)");
    this.#open = open;
    Object.freeze(this);
  }

  /**
   * Opens an adaptor with one driver per authority. Use `ListDriver` to compose them in order.
   * A legacy array uses the same ordered rule.
   * @throws `UnsupportedError` with the code `bigip.call.async-in-sync` for an async exchange, resolver or credentials
   * function.
   */
  static open(drivers: Drivers, options?: SyncAdaptorOptions): Adaptor {
    const list = nativeDrivers(drivers, true);
    const settings = nativeSettings(options, true);
    return block(options, (sync, call) => native().adaptorOpen(sync, call, list, options?.journal ?? null, ...settings),
      handle => new Adaptor(made, new Opened(handle)), OPEN_NAMES);
  }

  /** The connected estate across this adaptor's authorities. No I/O. */
  estate(): SyncConnectedEstate { return new SyncConnectedEstate(made, this.#open); }

  /** The device of an authority. No I/O. */
  device(authority: string): Device {
    return deviceOf(unwrap(native().adaptorDevice(this.#open.handle, String(authority))), String(authority));
  }

  /** Finds a run by its ID, from this or another process. */
  run(id: string, options?: SyncOptions): Run {
    const { handle } = this.#open;
    return block(options, (sync, call) => native().adaptorRun(sync, call, handle, String(id)), runOf);
  }

  /** Finds the run of a request ID, or null. It compares nothing else, and `tx.findRun()` also compares the change. */
  runForRequest(requestId: string, options?: SyncOptions): Run | null {
    const { handle } = this.#open;
    try {
      return block(options, (sync, call) => native().adaptorRunForRequest(sync, call, handle, String(requestId)), runOf);
    } catch (error) {
      return noRun(error);
    }
  }

  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  recover(options?: SyncOptions): readonly RunStatus[] {
    const { handle } = this.#open;
    return block(options, (sync, call) => native().adaptorRecover(sync, call, handle), statusesOf);
  }

  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  close(): void { this.#open.close(); }

  [Symbol.dispose](): void { this.#open.close(); }
}

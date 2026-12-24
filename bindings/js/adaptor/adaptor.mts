// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The adaptor. The package exports it through adaptor/index.mts.

import { made, onlyLibrary } from "../internal.mjs";
import { native, unwrap, wait } from "./call.mjs";
import { deviceOf } from "./device.mjs";
import type { Device } from "./device.mjs";
import { SETTINGS, nativeDrivers, nativeSettings } from "./drivers.mjs";
import type { Drivers, DriverSettings } from "./drivers.mjs";
import { isBigipError, localError } from "./errors.mjs";
import type { AdaptorHandle } from "./host.mjs";
import { runOf, statusesOf } from "./run.mjs";
import type { Run, RunStatus, WaitOptions } from "./run.mjs";

/** Options of `Adaptor.open`. */
export interface AdaptorOptions extends DriverSettings, WaitOptions {
  /** Directory of a durable journal. Without it, the journal is in memory and ends with the process. */
  journal?: string | null | undefined;
}

/** The handle of an open adaptor, for the two entries. */
export class Opened {
  readonly #handle: AdaptorHandle;
  #closed = false;

  constructor(handle: AdaptorHandle) { this.#handle = handle; }

  get handle(): AdaptorHandle {
    if (this.#closed) throw localError("invalid", "bigip.adaptor.closed", "the adaptor is closed");
    return this.#handle;
  }

  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    native().close(this.#handle);
  }
}

export const OPEN_NAMES: readonly string[] = ["journal", ...SETTINGS];

/** Null for a request ID that has no run. */
export function noRun(error: unknown): null {
  if (isBigipError(error) && error.code === "bigip.run.not-found") return null;
  throw error;
}

/**
 * The adaptor. `Adaptor.open(drivers)` opens it, and `adaptor.device(authority)` gives a device, which loads views and
 * makes transactions. Each call that does I/O gives a Promise and takes `{ signal }`.
 *
 * @example
 * ```ts
 * const https = Connection.https("bigip.example:443", "admin");
 * await using adaptor = await Adaptor.open({ "east-a": new RestDriver(https) }, {
 *   credentials: (authority, account) => vault.password(authority, account),
 * });
 * const device = adaptor.device("east-a");
 * const pool = device.key("ltm/pool", "/Common/web");
 * await using tx = device.transaction({ requestId: "change-1" });
 * tx.set(pool, ["members", "/Common/web1:80", "ratio"], 5);
 * const outcome = await tx.commit({ signal: AbortSignal.timeout(30_000) });
 * ```
 */
export class Adaptor implements AsyncDisposable {
  readonly #open: Opened;

  private constructor(token: typeof made, open: Opened) {
    onlyLibrary(token, "use Adaptor.open(drivers)");
    this.#open = open;
    Object.freeze(this);
  }

  /**
   * Opens an adaptor for drivers keyed by authority. A list is the order of the drivers of that authority: a read uses
   * the next driver only when the one before it did not send.
   */
  static async open(drivers: Drivers, options?: AdaptorOptions): Promise<Adaptor> {
    const list = nativeDrivers(drivers, false);
    const settings = nativeSettings(options, false);
    return wait(options, (sync, call) => native().adaptorOpen(sync, call, list, options?.journal ?? null, ...settings),
      handle => new Adaptor(made, new Opened(handle)), OPEN_NAMES);
  }

  /** The device of an authority. No I/O. */
  device(authority: string): Device {
    return deviceOf(unwrap(native().adaptorDevice(this.#open.handle, String(authority))), String(authority));
  }

  /** Finds a run by its ID, from this or another process. */
  async run(id: string, options?: WaitOptions): Promise<Run> {
    const { handle } = this.#open;
    return wait(options, (sync, call) => native().adaptorRun(sync, call, handle, String(id)), runOf);
  }

  /**
   * Finds the run of a request ID that the program gave to a transaction, or null. It reads only the journal, and it
   * compares nothing else. `tx.findRun()` also compares the change.
   */
  async runForRequest(requestId: string, options?: WaitOptions): Promise<Run | null> {
    const { handle } = this.#open;
    return wait(options, (sync, call) => native().adaptorRunForRequest(sync, call, handle, String(requestId)), runOf)
      .catch(noRun);
  }

  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  async recover(options?: WaitOptions): Promise<readonly RunStatus[]> {
    const { handle } = this.#open;
    return wait(options, (sync, call) => native().adaptorRecover(sync, call, handle), statusesOf);
  }

  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  async close(): Promise<void> { this.#open.close(); }

  async [Symbol.asyncDispose](): Promise<void> { this.#open.close(); }
}

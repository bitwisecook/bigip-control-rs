// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The adaptor. The package exports it through adaptor/index.mts.

import { made, onlyLibrary } from "../internal.mjs";
import { native, unwrap, wait } from "./call.mjs";
import { ConnectedEstate } from "./association.mjs";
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
 * Opens drivers for one or more authorities and gives access to their devices and recorded runs.
 *
 * @remarks
 * Call {@link Adaptor.open} and await the adaptor. {@link Adaptor.device} then selects an
 * [authority](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Authority) without reading it.
 * Await {@link Device.load} to read its objects. For connected changes that must recover
 * after the process ends, configure {@link AdaptorOptions.journal | a durable journal}.
 * {@link Adaptor.run} reopens a recorded run using its ID. Pass an `AbortSignal` in the
 * {@link WaitOptions | wait options} of an I/O method to control the caller's wait.
 *
 * <a id="adaptor-drivers-diagram"></a>
 *
 * [![The adaptor connects the model to the driver and transport.](../../../docs/guides/control-layers.svg)](https://bitwisecook.github.io/bigip-control-rs/docs/design/layers.html#control-layer-diagram)
 *
 * [Adaptor architecture](https://bitwisecook.github.io/bigip-control-rs/docs/design/layers.html#the-adaptor) ·
 * [Node.js manual](https://bitwisecook.github.io/bigip-control-rs/bindings/js/README.html#open-an-adaptor) ·
 * [Synchronous entry](https://bitwisecook.github.io/bigip-control-rs/bindings/js/README.html#the-sync-entry)
 *
 * <a id="example"></a>
 *
 * ### Open one saved source
 * Run `node bindings/js/examples/adaptor/archive-evidence.mts` from the source tree or the unpacked manual.
 * Expect `snapshot present /Tenant/App/backend`. The driver reads the saved SCF.
 *
 * [Download the complete example](https://bitwisecook.github.io/bigip-control-rs/bindings/js/examples/adaptor/archive-evidence.mts).
 *
 * {@includeCode ../examples/adaptor/archive-evidence.mts}
 */
export class Adaptor implements AsyncDisposable {
  readonly #open: Opened;

  private constructor(token: typeof made, open: Opened) {
    onlyLibrary(token, "use Adaptor.open(drivers)");
    this.#open = open;
    Object.freeze(this);
  }

  /**
   * Opens an adaptor with one driver per authority. Use a `ListDriver` to compose drivers in order.
   * A legacy array uses the same ordered rule.
   */
  static async open(drivers: Drivers, options?: AdaptorOptions): Promise<Adaptor> {
    const list = nativeDrivers(drivers, false);
    const settings = nativeSettings(options, false);
    return wait(options, (sync, call) => native().adaptorOpen(sync, call, list, options?.journal ?? null, ...settings),
      handle => new Adaptor(made, new Opened(handle)), OPEN_NAMES);
  }

  /** The connected estate across this adaptor's authorities. No I/O. */
  estate(): ConnectedEstate { return new ConnectedEstate(made, this.#open); }

  /** The device of an authority. No I/O. */
  device(authority: string): Device {
    return deviceOf(unwrap(native().adaptorDevice(this.#open.handle, String(authority))), String(authority));
  }

  /**
   * Reopens a run by ID in this adaptor's journal. Use the same durable journal
   * to reopen it from another process. Call `status()` to inspect the record or
   * `outcome()` to continue that run.
   *
   * [Reopen the run after a lost reply](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/javascript/checked-execution.html#recover-the-same-run)
   */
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

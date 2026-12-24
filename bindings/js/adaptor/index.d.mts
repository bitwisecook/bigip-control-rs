// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { JsonValue } from "../model/index.mjs";
import type { Device } from "./device.mjs";
import type { Drivers } from "./drivers.mjs";
import type { Providers } from "./providers.mjs";
import type { Run, RunStatus, WaitOptions } from "./run.mjs";

export * from "./errors.mjs";
export * from "./key.mjs";
export * from "./view.mjs";
export * from "./claim.mjs";
export * from "./preview.mjs";
export * from "./run.mjs";
export * from "./transaction.mjs";
export * from "./device.mjs";
export * from "./fixture.mjs";
export * from "./drivers.mjs";
export * from "./providers.mjs";

/**
 * Key of an object: its authority, its kind in catalogue form, such as `"ltm/pool"`, and its name. It is the same
 * for REST and tmsh, which spell paths differently. The partition is the first folder of the name.
 */
export interface ObjectId {
  authority: string;
  kind: string;
  name: string;
}

/** State of one object. `revision` identifies the observed version. */
export type Observation =
  | { state: "unknown" | "absent" }
  | { state: "versioned_absent"; revision: string }
  | { state: "present"; revision: string; value: JsonValue; restorable: boolean; owner?: string | null };

/**
 * The adaptor. `Adaptor.open(drivers)` opens it, and `adaptor.device(authority)` gives a device, which loads views and
 * makes transactions. Each call that does I/O gives a Promise and takes `{ signal }`.
 *
 * @example
 * ```ts
 * const https = Connection.https("bigip.example:443", "admin");
 * const providers = Providers.inMemory().credentials((authority, account) => vault.password(authority, account));
 * await using adaptor = await Adaptor.open({ "east-a": new RestDriver(https) }, { providers });
 * const device = adaptor.device("east-a");
 * const pool = device.key("ltm/pool", "/Common/web");
 * await using tx = device.transaction({ requestId: "change-1" });
 * tx.set(pool, ["members", "/Common/web1:80", "ratio"], 5);
 * const outcome = await tx.commit({ signal: AbortSignal.timeout(30_000) });
 * ```
 */
export class Adaptor implements AsyncDisposable {
  private constructor();
  /**
   * Opens an adaptor for drivers keyed by authority. A list is the order of the drivers of that authority. `providers`
   * has the journal, the resolver of secrets and the credentials function; by default the journal is in memory.
   */
  static open(drivers: Drivers, options?: { providers?: Providers | null | undefined } & WaitOptions): Promise<Adaptor>;
  /** The device of an authority. No I/O. */
  device(authority: string): Device;
  /** Finds a run by its ID, from this or another process. */
  run(id: string, options?: WaitOptions): Promise<Run>;
  /**
   * Finds the run of a request ID that the program gave to a transaction, or null. It reads only the journal, and it
   * compares nothing else. `tx.findRun()` also compares the change.
   */
  runForRequest(requestId: string, options?: WaitOptions): Promise<Run | null>;
  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  recover(options?: WaitOptions): Promise<readonly RunStatus[]>;
  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  close(): Promise<void>;
  [Symbol.asyncDispose](): Promise<void>;
}

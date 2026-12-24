// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A durable run, its status and its outcome, and the options of each async call.

import type { BigipError } from "./errors.mjs";
import type { Providers } from "./providers.mjs";

/** The status of a run, from the journal. */
export interface RunStatus {
  readonly id: string;
  /** Such as `admitted`, `prepared`, `committed`, `stopped`, `satisfied` or `in-doubt`. */
  readonly state: string;
  readonly attempts: number;
  /** Why the run did not commit or is in doubt, or null. */
  readonly cause: BigipError | null;
}

/**
 * The options of each async call. An abort rejects the promise with `signal.reason` at once. Before the admission, it
 * also ends the request: nothing is sent, and there is no run. After the admission, it stops only the wait.
 */
export interface WaitOptions {
  signal?: AbortSignal;
}

/** Options of a raw operation of a driver: its providers, whose credentials function gives the password, and the wait. */
export interface DriverOptions extends WaitOptions {
  providers?: Providers | null;
}

/** A durable run. `adaptor.run(id)` finds it from another process. */
export class Run {
  private constructor();
  readonly id: string;
  /** The status. It reads only the journal. */
  status(options?: WaitOptions): Promise<RunStatus>;
  /** Continues the run until it has an outcome or is in doubt. An abort ends the wait only. */
  outcome(options?: WaitOptions): Promise<Outcome>;
  /** Asks the core to stop the run at the next safe point. */
  stop(options?: WaitOptions): Promise<RunStatus>;
}

/** The outcome of a run. */
export class Outcome {
  private constructor();
  /** True when the run committed. False when the device already had the values. */
  readonly committed: boolean;
  /** Attempt that committed, or null. */
  readonly attempt: string | null;
  readonly run: Run | null;
  /** Accepts the steps of the revert that have no inverse. Without this, `revert` refuses them. */
  acceptIrreversible(): void;
  /** Refuses every step of the revert that has no inverse, also after an accept. */
  forbidIrreversible(): void;
  /** Accepts a revert that runs as ordered groups. */
  acceptOrdered(): void;
  /** A new transaction that restores the values before the run, and its outcome. */
  revert(options?: WaitOptions): Promise<Outcome>;
}

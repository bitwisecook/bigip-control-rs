// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A durable run, its status and its outcome, and the options of each async call.

import type { AnyBigipError } from "./errors.mjs";
import type { Providers } from "./providers.mjs";

/** The states of a run. The set is closed: the native module and these types are one package. */
export type RunState =
  | "admitted" | "prepared" | "in-doubt" | "committed" | "satisfied" | "not-committed" | "refused" | "lost-race"
  | "stopped";

/** The status of a run, from the journal. */
export interface RunStatus {
  readonly id: string;
  readonly state: RunState;
  readonly attempts: number;
  /** Why the run did not commit or is in doubt, or what a revert did not find, or null. */
  readonly cause: AnyBigipError | null;
}

/**
 * The options of each async call. An abort rejects the promise with `signal.reason` at once. Before the admission, it
 * also ends the request: nothing is sent, and there is no run. After the admission, it stops only the wait.
 */
export interface WaitOptions {
  signal?: AbortSignal | undefined;
}

/** Options of a raw operation of a driver: its providers, whose credentials function gives the password, and the wait. */
export interface DriverOptions extends WaitOptions {
  providers?: Providers | null | undefined;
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

/** What each outcome can do. */
interface OutcomeActions {
  readonly run: Run;
  /** Accepts the steps of the revert that have no inverse. Without this, `revert` refuses them. */
  acceptIrreversible(): void;
  /** Refuses every step of the revert that has no inverse, also after an accept. */
  forbidIrreversible(): void;
  /** Accepts a revert that runs as ordered groups. */
  acceptOrdered(): void;
  /** A new transaction that restores the values before the run, and its outcome. */
  revert(options?: WaitOptions): Promise<Outcome>;
}

/**
 * The outcome of a run. The device has the values of the change: a failure is always an error, and not an outcome.
 * `committed` is false if no evidence shows that this run made the change. The device had the values before, or a
 * declaration was sent and its answer was lost. The `state` is then `satisfied`, and there is nothing to revert.
 */
export type Outcome = OutcomeActions & (
  | { readonly state: "committed"; readonly committed: true; readonly attempt: string }
  | { readonly state: "satisfied"; readonly committed: false; readonly attempt: null }
);

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A durable run, its status and its outcome, and the options of each call.

import { made, onlyLibrary } from "../internal.mjs";
import { native, wait } from "./call.mjs";
import type { DriverSettings } from "./drivers.mjs";
import { makeError } from "./errors.mjs";
import type { AnyBigipError } from "./errors.mjs";
import type { OutcomeHandle, RawOutcome, RawRun, RawStatus, RunHandle } from "./host.mjs";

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

/** Options of a raw operation of a driver: the functions that it asks for a password or a secret, and the wait. */
export interface DriverOptions extends DriverSettings, WaitOptions {}

/** The limit of a sync wait in milliseconds. 0 or no value has no limit. */
export interface SyncOptions {
  timeout?: number | undefined;
}

/** The status of a run, from the journal. */
export function statusOf(raw: RawStatus): RunStatus {
  const cause = raw.cause === null ? null : makeError(raw.cause);
  return Object.freeze({ id: raw.id, state: raw.state, attempts: raw.attempts, cause });
}

export const statusesOf = (raw: readonly RawStatus[]): readonly RunStatus[] => Object.freeze(raw.map(statusOf));

export let runOf: (raw: RawRun) => Run;

/** A durable run. `adaptor.run(id)` finds it from another process. */
export class Run {
  readonly #handle: RunHandle;
  readonly id: string;

  static { runOf = raw => new Run(made, raw); }

  private constructor(token: typeof made, [handle, id]: RawRun) {
    onlyLibrary(token, "a run comes from a transaction or adaptor.run(id)");
    this.#handle = handle;
    this.id = id;
    Object.freeze(this);
  }

  /** The status. It reads only the journal. */
  async status(options?: WaitOptions): Promise<RunStatus> {
    return wait(options, (sync, call) => native().runStatus(sync, call, this.#handle), statusOf);
  }

  /** Continues the run until it has an outcome or is in doubt. An abort ends the wait only. */
  async outcome(options?: WaitOptions): Promise<Outcome> {
    return wait(options, (sync, call) => native().runOutcome(sync, call, this.#handle), outcomeOf);
  }

  /** Asks the core to stop the run at the next safe point. */
  async stop(options?: WaitOptions): Promise<RunStatus> {
    return wait(options, (sync, call) => native().runStop(sync, call, this.#handle), statusOf);
  }
}

/** What each outcome can do. */
export interface OutcomeActions {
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

/** What the outcomes of the two entries have. */
export class OutcomeFacts {
  readonly #handle: OutcomeHandle;
  readonly state: "committed" | "satisfied";
  readonly committed: boolean;
  readonly attempt: string | null;

  constructor([handle, committed, attempt]: RawOutcome) {
    this.#handle = handle;
    this.state = committed ? "committed" : "satisfied";
    this.committed = committed;
    this.attempt = attempt;
  }

  acceptIrreversible(): void { native().outcomeAcceptIrreversible(this.#handle); }
  forbidIrreversible(): void { native().outcomeForbidIrreversible(this.#handle); }
  acceptOrdered(): void { native().outcomeAcceptOrdered(this.#handle); }
}

/** The union, in the class that has its name. */
type EitherOutcome = Outcome;

const OutcomeClass = class Outcome extends OutcomeFacts implements OutcomeActions {
  readonly #handle: OutcomeHandle;
  readonly run: Run;

  constructor(raw: RawOutcome) {
    super(raw);
    this.#handle = raw[0];
    this.run = runOf(native().outcomeRun(this.#handle));
    Object.freeze(this);
  }

  async revert(options?: WaitOptions): Promise<EitherOutcome> {
    return wait(options, (sync, call) => native().outcomeRevert(sync, call, this.#handle), outcomeOf);
  }
};

export const outcomeOf = (raw: RawOutcome): Outcome => new OutcomeClass(raw) as unknown as Outcome;

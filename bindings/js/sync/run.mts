// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A durable run and its outcome, for the sync entry.

import { block, native } from "../adaptor/call.mjs";
import type { OutcomeHandle, RawOutcome, RawRun, RunHandle } from "../adaptor/host.mjs";
import { OutcomeFacts, statusOf } from "../adaptor/run.mjs";
import type { RunStatus, SyncOptions } from "../adaptor/run.mjs";
import { made, onlyLibrary } from "../internal.mjs";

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
  status(options?: SyncOptions): RunStatus {
    return block(options, (sync, call) => native().runStatus(sync, call, this.#handle), statusOf);
  }

  /** Continues the run until it has an outcome or is in doubt. A limit ends the wait only. */
  outcome(options?: SyncOptions): Outcome {
    return block(options, (sync, call) => native().runOutcome(sync, call, this.#handle), outcomeOf);
  }

  /** Asks the core to stop the run at the next safe point. */
  stop(options?: SyncOptions): RunStatus {
    return block(options, (sync, call) => native().runStop(sync, call, this.#handle), statusOf);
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
  revert(options?: SyncOptions): Outcome;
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

  revert(options?: SyncOptions): EitherOutcome {
    return block(options, (sync, call) => native().outcomeRevert(sync, call, this.#handle), outcomeOf);
  }
};

export const outcomeOf = (raw: RawOutcome): Outcome => new OutcomeClass(raw) as unknown as Outcome;

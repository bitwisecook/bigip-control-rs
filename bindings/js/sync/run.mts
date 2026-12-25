// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A durable run and its outcome, for the sync entry.

import { temporaryFilesOf } from "../adaptor/as3.mjs";
import type { TemporaryFile } from "../adaptor/as3.mjs";
import { block, native } from "../adaptor/call.mjs";
import type { OutcomeHandle, RawOutcome, RawRun, RunHandle } from "../adaptor/host.mjs";
import { DECISION, OutcomeFacts, decisionOf, reviewOf, statusOf } from "../adaptor/run.mjs";
import type { RunDecision, RunReview, RunStatus, SyncOptions } from "../adaptor/run.mjs";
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

  /**
   * The temporary files that the AS3 deployment made. The list is empty while the run has no result. It reads only
   * the journal.
   */
  temporaryFiles(options?: SyncOptions): readonly TemporaryFile[] {
    return block(options, (sync, call) => native().runTemporaryFiles(sync, call, this.#handle), temporaryFilesOf);
  }

  /**
   * Reads what the device shows for a run in doubt that no later read can settle: a change of an iApp service or an
   * iApps LX block whose answer was lost. It changes nothing on the device. Another run is refused with
   * `bigip.run.not-closable`: call `outcome`.
   */
  review(options?: SyncOptions): RunReview {
    return block(options, (sync, call) => native().runReview(sync, call, this.#handle), reviewOf);
  }

  /**
   * Ends a run in doubt after a review. The run no longer holds the device and is never sent again. Its state stays
   * `in-doubt`, because the result is still not known. The device stays as it is, and an object that the run made gets
   * no owner: `device.adopt` gives it one. It is refused with `bigip.preview.changed` if the device shows something
   * else than the review, and with `bigip.lock.held` before `closeAfter`.
   */
  close(review: Pick<RunReview, "digest">, options: RunDecision & SyncOptions): RunStatus {
    const decision = decisionOf(review, options);
    return block(options, (sync, call) => native().runClose(sync, call, this.#handle, ...decision), statusOf, DECISION);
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

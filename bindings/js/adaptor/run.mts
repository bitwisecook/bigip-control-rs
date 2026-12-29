// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A durable run, its status and its outcome, and the options of each call.

import { made, onlyLibrary, optionsOf } from "../internal.mjs";
import { temporaryFilesOf } from "./as3.mjs";
import type { TemporaryFile } from "./as3.mjs";
import { native, wait } from "./call.mjs";
import type { DriverSettings } from "./drivers.mjs";
import { argumentError, makeError } from "./errors.mjs";
import type { AnyBigipError } from "./errors.mjs";
import type { OutcomeHandle, RawKey, RawOutcome, RawRun, RawStatus, RunHandle } from "./host.mjs";
import { keyFrom } from "./key.mjs";
import type { Key } from "./key.mjs";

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
  /** The decision of `run.close`, or null. */
  readonly closed: RunClosure | null;
}

/** Who ended a run in doubt, why and when, with the digest of the review that they decided on. */
export interface RunClosure {
  readonly actor: string;
  readonly reason: string;
  readonly at: Date;
  readonly digest: string;
}

/** What the device shows for a run in doubt, for `run.close`. */
export interface RunReview {
  /** The run ID. */
  readonly run: string;
  /** The target of the change without a known result. */
  readonly target: Key;
  /**
   * The objects on the device now, or an empty list if the target is absent. For a new iApps LX block, each block with
   * its name and template. Another program can have made them.
   */
  readonly present: readonly { readonly key: Key; readonly generation: number | null }[];
  /** The earliest time for a close. Before it, the device can still work on the request. */
  readonly closeAfter: Date;
  /** The digest of the run and of the objects. */
  readonly digest: string;
}

/** Who ends a run in doubt, and why. */
export interface RunDecision {
  actor: string;
  reason: string;
}

/**
 * The options of each async call. An abort rejects the promise with `signal.reason`.
 * Before admission it ends the request with no recorded run or native write.
 * After admission it ends the caller's wait and the run can continue.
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
  return Object.freeze({ id: raw.id, state: raw.state, attempts: raw.attempts, cause, closed: closureOf(raw.closed) });
}

const dateOf = (seconds: number): Date => new Date(seconds * 1000);

function closureOf(json: string | null): RunClosure | null {
  if (json === null) return null;
  const { actor, reason, at, digest } = JSON.parse(json);
  return Object.freeze({ actor, reason, at: dateOf(at), digest });
}

/** What the device shows for a run in doubt, from the JSON of the library. */
export function reviewOf(json: string): RunReview {
  const { run, target, present, close_after: closeAfter, digest } = JSON.parse(json);
  const objects = present.map(({ object, generation }: { object: RawKey; generation: number | null }) =>
    Object.freeze({ key: keyFrom(object), generation }));
  return Object.freeze({
    run, target: keyFrom(target), present: Object.freeze(objects), closeAfter: dateOf(closeAfter), digest,
  });
}

/** The options of `run.close` that are not about the wait. */
export const DECISION: readonly string[] = ["actor", "reason"];

export function decisionOf(
  review: Pick<RunReview, "digest">, options: RunDecision,
): [digest: string, actor: string, reason: string] {
  const { actor, reason } = optionsOf(options, [...DECISION, "signal", "timeout"], DECISION);
  if (typeof review?.digest !== "string") throw argumentError("close needs the result of review()");
  return [review.digest, String(actor), String(reason)];
}

export const statusesOf = (raw: readonly RawStatus[]): readonly RunStatus[] => Object.freeze(raw.map(statusOf));

export let runOf: (raw: RawRun) => Run;

/**
 * An admitted operation in its journal. `status()` reads the record.
 * `outcome()` can continue the same operation and resolve an uncertain attempt.
 * Reopen it by ID from another process with the same durable journal.
 *
 * [Node.js recovery](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/javascript/checked-execution.html#recover-the-same-run) ·
 * [TypeScript recovery](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/typescript/checked-execution.html#narrow-a-checked-result) ·
 * [Run admission and caller waits](https://bitwisecook.github.io/bigip-control-rs/docs/design/async-calls.html#run-admission-and-caller-waits)
 */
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

  /**
   * Reads a snapshot of the recorded run status. This reads the journal
   * without contacting BIG-IP.
   *
   * [Inspect an admitted Node.js run](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/javascript/checked-execution.html#inspect-an-admitted-run) ·
   * [Inspect the same run in TypeScript](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/typescript/checked-execution.html#narrow-a-checked-result)
   */
  async status(options?: WaitOptions): Promise<RunStatus> {
    return wait(options, (sync, call) => native().runStatus(sync, call, this.#handle), statusOf);
  }

  /**
   * Reads the recorded outcome or continues this run. An unfinished run can
   * contact BIG-IP and can remain in doubt. An abort ends the caller's wait.
   *
   * [Recover the same run in Node.js](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/javascript/checked-execution.html#recover-the-same-run) ·
   * [Recover the same run in TypeScript](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/typescript/checked-execution.html#narrow-a-checked-result)
   */
  async outcome(options?: WaitOptions): Promise<Outcome> {
    return wait(options, (sync, call) => native().runOutcome(sync, call, this.#handle), outcomeOf);
  }

  /** Asks the core to stop the run at the next safe point. */
  async stop(options?: WaitOptions): Promise<RunStatus> {
    return wait(options, (sync, call) => native().runStop(sync, call, this.#handle), statusOf);
  }

  /**
   * The temporary files that the AS3 deployment made. The list is empty while the run has no result. It reads only
   * the journal.
   */
  async temporaryFiles(options?: WaitOptions): Promise<readonly TemporaryFile[]> {
    return wait(options, (sync, call) => native().runTemporaryFiles(sync, call, this.#handle), temporaryFilesOf);
  }

  /**
   * Reads what the device shows for a run in doubt that no later read can settle: a change of an iApp service or an
   * iApps LX block whose answer was lost. It changes nothing on the device. Another run is refused with
   * `bigip.run.not-closable`: call `outcome`.
   */
  async review(options?: WaitOptions): Promise<RunReview> {
    return wait(options, (sync, call) => native().runReview(sync, call, this.#handle), reviewOf);
  }

  /**
   * Ends a run in doubt after a review. The run no longer holds the device and is never sent again. Its state stays
   * `in-doubt`, because the result is still not known. The device stays as it is, and an object that the run made gets
   * no owner: `device.adopt` gives it one. It is refused with `bigip.preview.changed` if the device shows something
   * else than the review, and with `bigip.lock.held` before `closeAfter`.
   */
  async close(review: Pick<RunReview, "digest">, options: RunDecision & WaitOptions): Promise<RunStatus> {
    const decision = decisionOf(review, options);
    return wait(options, (sync, call) => native().runClose(sync, call, this.#handle, ...decision), statusOf, DECISION);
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
  /**
   * Starts a checked inverse transaction with its own run and request ID.
   * A satisfied run owns no change and rejects with `bigip.revert.not-owned`.
   * The returned {@link OutcomeActions.run | run} belongs to the inverse.
   * If the wait fails with an inverse run ID, reopen that run.
   */
  revert(options?: WaitOptions): Promise<Outcome>;
}

/**
 * The result of a run that reached the requested values.
 *
 * With `state: "committed"`, the `attempt` names the write that this run owns.
 * With `state: "satisfied"`, the run found the desired values but has no proof
 * that it wrote them. That result has `committed: false` and `attempt: null`.
 * An unfinished or failed run can reject while you wait for its outcome.
 *
 * Read {@link OutcomeActions.run | run} and the result fields locally.
 * Await {@link OutcomeActions.revert | revert()} to restore the values through
 * a new checked transaction. Save the new run ID separately.
 *
 * [Run the prepare, commit and revert fixture](https://bitwisecook.github.io/bigip-control-rs/bindings/js/examples/adaptor/prepared-switch.mts) ·
 * [Shared execution sequence](https://bitwisecook.github.io/bigip-control-rs/docs/design/execution-timelines.html#checked-execution-sequence)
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

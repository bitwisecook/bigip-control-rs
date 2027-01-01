// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A transaction, the values of an edit, and a prepared transaction.

import { made, onlyLibrary, optionsOf } from "../internal.mjs";
import { SecretToken } from "../secret/secret.mjs";
import { reviewsOf } from "./as3.mjs";
import type { TenantReview } from "./as3.mjs";
import { native, nothing, path, unwrap, wait } from "./call.mjs";
import { argumentError, makeError, rangeError } from "./errors.mjs";
import type { AnyBigipError } from "./errors.mjs";
import type {
  DeviceHandle, DraftHandle, PreparedHandle, RawDraft, RawEdit, RawPrepared, RawValue, Result,
} from "./host.mjs";
import { keyOf, keyTexts } from "./key.mjs";
import type { Key } from "./key.mjs";
import { previewOf } from "./preview.mjs";
import type { Preview, StoredPreview } from "./preview.mjs";
import { outcomeOf, runOf, statusOf } from "./run.mjs";
import type { Outcome, Run, RunStatus, WaitOptions } from "./run.mjs";
import type { Value } from "./view.mjs";

/** A value of the program for an edit: a scalar, a list of scalars, or a value from a view. */
export type Scalar = string | number | bigint | boolean;

export type FieldInput = Scalar | readonly Scalar[] | Value;

/** A path of a field, such as `["members", "/Common/web1:80", "ratio"]`. */
export type FieldPath = string | readonly string[];

/** A value that another resource gives later, for `tx.converge`. Qualify refuses until a later edit gives it. */
export class Pending {
  /** What gives the value, such as `the cloud address`. */
  readonly source: string;

  constructor(source: string) {
    if (typeof source !== "string") throw argumentError("the source of a pending value is text");
    this.source = source;
    Object.freeze(this);
  }
}

/** The request ID of the program. Keep it before the commit: `draft.findRun` finds the run with it. */
export interface RequestIdentity {
  requestId: string;
}

/** Options of a new transaction. */
export interface TransactionOptions {
  /** Request ID. A second submit with it finds the same run. */
  requestId?: string | null | undefined;
  /** Owner. A claim of another owner is a blocker. Without one, only unclaimed objects change. */
  owner?: string | null | undefined;
}

/** A value of the program as the native module reads it. A value from a view is also accepted. */
function plain(value: FieldInput | Value | null): RawValue {
  if (value instanceof Pending) throw argumentError("give a Pending value to converge, or use tx.pending");
  if (Array.isArray(value)) return value.map(plain);
  if (value !== null && typeof value === "object" && "type" in value) {
    return value.type === "list" ? value.items.map(plain) : value.value;
  }
  return value as RawValue;
}

export let preparedOf: (raw: RawPrepared) => Prepared;

/**
 * An admitted transaction that has staged the steps before its switch.
 *
 * Await {@link Draft.prepare} to get this handle. It can write drafts and hold locks.
 * Read {@link Prepared.preview} or {@link Prepared.run} locally. Await
 * {@link Prepared.commit} to send the switch or {@link Prepared.stop} to end
 * the preparation before it sends. When either method enters native execution,
 * it consumes the handle. A second use rejects with `bigip.prepare.done`.
 *
 * Use `await using` to release the handle. To end the preparation immediately,
 * call `stop()` while you still have it. The `bigip-control/sync` entry returns
 * these results on the caller's thread and uses `timeout` in milliseconds.
 * The main entry returns promises and takes an `AbortSignal` in {@link WaitOptions}.
 * Use only synchronous exchange, credentials and resolver callbacks with the
 * sync entry. Async callbacks need the event loop while a sync call holds it.
 *
 * <a id="prepared-switch-example"></a>
 *
 * Run the [complete fixture](https://bitwisecook.github.io/bigip-control-rs/bindings/js/examples/adaptor/prepared-switch.mts)
 * with Node.js 24 or later. It prepares a pool-member change, commits the same
 * run, then reverts it in a separate run. A second preparation stops through
 * the sync entry and releases its locks. Expect `prepared 2n`, `committed 5n`,
 * `reverted 2n` and `stopped 2n`.
 *
 * {@includeCode ../examples/adaptor/prepared-switch.mts}
 *
 * [Shared execution sequence](https://bitwisecook.github.io/bigip-control-rs/docs/design/execution-timelines.html#checked-execution-sequence) ·
 * [Admission](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Admission) ·
 * [Callback contract](https://bitwisecook.github.io/bigip-control-rs/docs/design/async-calls.html#the-callback-abi)
 */
export class Prepared implements AsyncDisposable {
  readonly #handle: PreparedHandle;
  #closed = false;
  /** The admitted run. Await {@link Run.status} to read its recorded state. */
  readonly run: Run;
  /** The qualified preview that the run prepared. */
  readonly preview: Preview;

  static { preparedOf = raw => new Prepared(made, raw); }

  private constructor(token: typeof made, [handle, run, preview]: RawPrepared) {
    onlyLibrary(token, "a prepared transaction comes from tx.prepare()");
    this.#handle = handle;
    this.run = runOf(run);
    this.preview = previewOf(preview);
    Object.freeze(this);
  }

  /**
   * Sends the switch and waits for the {@link Outcome}. An abort ends the wait.
   * If the switch may have reached BIG-IP, retain {@link Prepared.run} and call
   * {@link Run.outcome} to resolve that attempt.
   */
  async commit(options?: WaitOptions): Promise<Outcome> {
    return wait(options, (sync, call) => native().preparedCommit(sync, call, this.#handle), outcomeOf);
  }

  /**
   * Ends preparation before the switch and releases its locks. It removes
   * staged drafts and copies. An earlier in-place store can remain.
   */
  async stop(options?: WaitOptions): Promise<RunStatus> {
    return wait(options, (sync, call) => native().preparedStop(sync, call, this.#handle), statusOf);
  }

  /**
   * Releases the handle and stops renewing its locks. The locks expire. At
   * the next recovery, the hold limit can abort the run. Use {@link Prepared.stop}
   * to end a preparation explicitly.
   */
  async close(): Promise<void> {
    if (this.#closed) return;
    this.#closed = true;
    native().close(this.#handle);
  }

  async [Symbol.asyncDispose](): Promise<void> { await this.close(); }
}

/** What the drafts of the two entries have. */
export abstract class DraftFacts {
  readonly #handle: DraftHandle;
  /** The request ID. A second submit with it finds the same run. */
  readonly requestId: string;

  /** @internal */
  protected constructor(token: typeof made | undefined, raw: RawDraft) {
    onlyLibrary(token, "use device.transaction(), device.restore(stored) or device.workloads");
    const [handle, requestId] = raw;
    this.#handle = handle;
    this.requestId = requestId;
  }

  /** The stored form of the preview, with no secret. `device.restore(stored)` gives the draft again. */
  stored(): StoredPreview { return JSON.parse(unwrap(native().txStored(this.#handle))); }
  /** The pure preview. It does no I/O. */
  preview(): Preview { return previewOf(unwrap(native().txPreview(this.#handle))); }
  /** What the last comparison found for each AS3 tenant. No I/O. */
  get tenantReviews(): readonly TenantReview[] { return reviewsOf(unwrap(native().txTenantReviews(this.#handle))); }
  /** Every reason why the end result of the edits is not valid. Pure. */
  check(): readonly AnyBigipError[] {
    return Object.freeze(unwrap(native().txCheck(this.#handle)).map(problem => makeError(problem)));
  }

  /**
   * Accepts the steps that have no inverse, which `preview().irreversible` lists. Without this, `submit` and `commit`
   * refuse them with `bigip.qualify.irreversible`. No I/O.
   */
  acceptIrreversible(): void { unwrap(native().txAcceptIrreversible(this.#handle)); }
  /** Refuses every step that has no inverse, also after an accept, with `bigip.call.irreversible`. No I/O. */
  forbidIrreversible(): void { unwrap(native().txForbidIrreversible(this.#handle)); }
  /**
   * Accepts an ordered plan: a change that no single driver carries runs as the groups that `preview().groups` lists,
   * each in its own native transaction. Without this, `submit`, `commit` and `prepare` refuse it with
   * `bigip.plan.ordered`. No I/O.
   */
  acceptOrdered(): void { unwrap(native().txAcceptOrdered(this.#handle)); }

  /**
   * Sets how long a prepared transaction waits for the program before it aborts, in milliseconds. The library counts
   * whole seconds, and a part of a second counts as one. No I/O.
   */
  setHoldLimitMs(milliseconds: number): void {
    if (typeof milliseconds !== "number") throw argumentError("a hold limit is a number of milliseconds");
    if (!(milliseconds >= 0 && Number.isSafeInteger(Math.ceil(milliseconds)))) {
      throw rangeError("a hold limit is a number of milliseconds from 0");
    }
    unwrap(native().txSetHoldLimit(this.#handle, Math.ceil(milliseconds / 1000)));
  }
}

export let draftOf: (raw: RawDraft) => Draft;

/**
 * A change that the journal can hold: the edits of a `Transaction`, or a workload. `await using` discards a draft without
 * a submit.
 */
export class Draft extends DraftFacts implements AsyncDisposable {
  readonly #handle: DraftHandle;
  #closed = false;

  static { draftOf = raw => new Draft(made, raw); }

  protected constructor();
  /** @internal */
  protected constructor(token: typeof made, raw: RawDraft);
  protected constructor(token?: typeof made, raw?: RawDraft) {
    super(token, raw as RawDraft);
    this.#handle = (raw as RawDraft)[0];
  }

  /** The run, from admission or from `findRun`, or null before it. No I/O. */
  get run(): Run | null {
    const raw = native().txRun(this.#handle);
    return raw === null ? null : runOf(raw);
  }

  /** Reads the baseline of each object that the edits name. */
  async load(options?: WaitOptions): Promise<void> {
    return wait(options, (sync, call) => native().txLoad(sync, call, this.#handle), nothing);
  }

  /**
   * Compares each AS3 tenant with the device, and reads the baselines as `load` does. AS3 makes and removes objects of
   * its own for a comparison, and a protected input goes to the device. So the account needs permission to change it.
   */
  async compare(options?: WaitOptions): Promise<void> {
    return wait(options, (sync, call) => native().txCompare(sync, call, this.#handle), nothing);
  }

  /** Reads the footprint again and checks it. No effect. */
  async qualify(options?: WaitOptions): Promise<Preview> {
    return wait(options, (sync, call) => native().txQualify(sync, call, this.#handle), previewOf);
  }

  /**
   * Finds the run that an earlier process made for the same change with this request ID, or null. It reads only the
   * journal, so it comes before `load`. A found run is then `tx.run`, and a commit sends nothing. It rejects with
   * `bigip.request.reused` if that run has another device, owner or edits.
   */
  async findRun(options?: WaitOptions): Promise<Run | null> {
    return wait(options, (sync, call) => native().txFindRun(sync, call, this.#handle),
      raw => (raw === null ? null : runOf(raw)));
  }

  /** Qualifies and admits the change with the request ID. Returns its run before waiting for the outcome. */
  async submit(options?: WaitOptions): Promise<Run> {
    return wait(options, (sync, call) => native().txSubmit(sync, call, this.#handle), runOf);
  }

  /**
   * Qualifies and admits the change, then waits for the outcome. An abort
   * rejects with the caller's `signal.reason`. Before admission, the request
   * ends with no recorded run and no native write. After admission, the run
   * can continue. Read its handle from `tx.run` and inspect its outcome.
   *
   * [Run the cancellation cases](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/javascript/checked-execution.html#stop-a-wait-at-the-admission-boundary)
   */
  async commit(options?: WaitOptions): Promise<Outcome> {
    return wait(options, (sync, call) => native().txCommit(sync, call, this.#handle), outcomeOf);
  }

  /**
   * Acquires locks and runs the steps that precede the switch. It returns a
   * {@link Prepared} handle with an admitted run and holds the switch for your
   * decision. The handle renews the locks until commit, stop, release or the hold limit.
   */
  async prepare(options?: WaitOptions): Promise<Prepared> {
    return wait(options, (sync, call) => native().txPrepare(sync, call, this.#handle), preparedOf);
  }

  /** Discards a draft without a submit. After a submit, the run continues. */
  async close(): Promise<void> {
    if (this.#closed) return;
    this.#closed = true;
    native().close(this.#handle);
  }

  async [Symbol.asyncDispose](): Promise<void> { await this.close(); }
}

/** How the change of an owner that traffic uses goes into effect. */
export type Activation = "copy" | "in-place";

/** The options of `tx.converge`. */
export interface ConvergeOptions {
  /** The fields that the program manages. The default is the fields given. */
  managed?: readonly string[] | null | undefined;
}

/** The edits of a transaction. An edit does no I/O. */
export interface Edits {
  /** Sets a field. Null is not a value: use `clear`. */
  set(key: Key, path: FieldPath, value: FieldInput): void;
  /** Gives a field back its default. */
  clear(key: Key, path: FieldPath): void;
  /** A value that another resource gives later. Qualify refuses until a later edit gives it. */
  pending(key: Key, path: FieldPath, source: string): void;
  /** Creates an object with these fields. */
  add(key: Key, fields: Readonly<Record<string, FieldInput>>): void;
  /** Deletes an object. */
  delete(key: Key): void;
  /**
   * Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes into effect. With
   * `in-place` the store and the apply run before the switch, and `preview().inPlace` lists the owner. No I/O.
   */
  activation(key: Key, mode: Activation): void;
  /**
   * Lets an edit of an original change the copy that a switch put in its place: a WAF policy or an access profile.
   * Call it before the load. The preview then names both objects in the warning `bigip.copy.followed`. Without it, such
   * a change is the blocker `bigip.copy.superseded`. No I/O.
   */
  followCopies(): void;
  /**
   * Makes each managed field have its desired value. A managed field with no desired value is cleared, and a field
   * that is not managed does not change. Without `managed`, the fields given are managed.
   */
  converge(key: Key, desired: Readonly<Record<string, FieldInput | Pending | null>>, options?: ConvergeOptions): void;
  /** Sets a field for a secret to a token. Only the driver gets the value, from the resolver in `secrets`. */
  secret(key: Key, path: FieldPath, token: SecretToken): void;
}

/** The edits of a draft on a device, for the transaction of each entry. */
export function editsOf(tx: DraftHandle, device: DeviceHandle): Edits {
  const done = (result: Result<unknown>): void => { unwrap(result); };
  const texts = (key: Key) => keyTexts(keyOf(key));
  return {
    set: (key, field, value) => done(native().txSet(tx, device, texts(key), path(field), plain(value))),
    clear: (key, field) => done(native().txClear(tx, device, texts(key), path(field))),
    pending: (key, field, source) => done(native().txPending(tx, device, texts(key), path(field), String(source))),
    add: (key, fields) => done(native().txAdd(tx, device, texts(key),
      Object.entries(fields).map(([name, value]): RawEdit => [name, plain(value), null]))),
    delete: key => done(native().txDelete(tx, device, texts(key))),
    activation: (key, mode) => done(native().txActivation(tx, device, texts(key), String(mode))),
    followCopies: () => done(native().txFollowCopies(tx)),
    converge: (key, desired, options) => {
      const { managed } = optionsOf(options, ["managed"]);
      const fields = Object.entries(desired).map(([name, value]): RawEdit => (value instanceof Pending
        ? [name, null, value.source] : [name, plain(value), null]));
      done(native().txConverge(tx, device, texts(key), fields, managed == null ? null : path(managed)));
    },
    secret: (key, field, token) => {
      if (!(token instanceof SecretToken)) throw argumentError("expected a SecretToken");
      done(native().txSecret(tx, device, texts(key), path(field), token.secret, token.source, token.version));
    },
  };
}

export let transactionOf: (raw: RawDraft, device: DeviceHandle) => Transaction;

/**
 * Drafts and applies one checked change against the observations of a device.
 *
 * @remarks
 * Start from `device.transaction` and add a local edit with {@link Transaction.set}.
 * Await {@link Transaction.load} to read its baseline and use {@link Transaction.preview}
 * to inspect the proposed change and blockers. The preview is local.
 * {@link Transaction.commit} qualifies and admits the change, then waits for the outcome.
 * After admission, stopping the caller wait does not stop the run. Use {@link Transaction.run}
 * to retain its identity and inspect its state before you submit any other request.
 *
 * <a id="transaction-execution-diagram"></a>
 *
 * [![A run records an admitted attempt before the caller can recover it.](../../../docs/guides/execution-flow.svg)](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/javascript/checked-execution.html#checked-execution-diagram)
 *
 * [Preview](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Preview) ·
 * [Run admission and caller waits](https://bitwisecook.github.io/bigip-control-rs/docs/design/async-calls.html#run-admission-and-caller-waits) ·
 * [Checked execution guide](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/javascript/checked-execution.html)
 *
 * <a id="example"></a>
 *
 * ### Preview, commit and revert a fixture member change
 * Run `node bindings/js/examples/adaptor/checked-pool-edit.mts`.
 * Expect `true committed 5 2`. The code checks that the preview leaves the original ratio in place.
 *
 * [Download the complete example](https://bitwisecook.github.io/bigip-control-rs/bindings/js/examples/adaptor/checked-pool-edit.mts).
 *
 * {@includeCode ../examples/adaptor/checked-pool-edit.mts}
 */
export class Transaction extends Draft implements Edits {
  readonly #edits: Edits;

  static { transactionOf = (raw, device) => new Transaction(made, raw, device); }

  private constructor(token: typeof made, raw: RawDraft, device: DeviceHandle) {
    super(token, raw);
    this.#edits = editsOf(raw[0], device);
  }

  /** Sets a field. Null is not a value: use `clear`. */
  set(key: Key, path: FieldPath, value: FieldInput): void { this.#edits.set(key, path, value); }
  /** Gives a field back its default. */
  clear(key: Key, path: FieldPath): void { this.#edits.clear(key, path); }
  /** A value that another resource gives later. Qualify refuses until a later edit gives it. */
  pending(key: Key, path: FieldPath, source: string): void { this.#edits.pending(key, path, source); }
  /** Creates an object with these fields. */
  add(key: Key, fields: Readonly<Record<string, FieldInput>>): void { this.#edits.add(key, fields); }
  /** Deletes an object. */
  delete(key: Key): void { this.#edits.delete(key); }
  /**
   * Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes into effect. With
   * `in-place` the store and the apply run before the switch, and `preview().inPlace` lists the owner. No I/O.
   */
  activation(key: Key, mode: Activation): void { this.#edits.activation(key, mode); }
  /**
   * Lets an edit of an original change the copy that a switch put in its place: a WAF policy or an access profile.
   * Call it before the load. The preview then names both objects in the warning `bigip.copy.followed`. Without it, such
   * a change is the blocker `bigip.copy.superseded`. No I/O.
   */
  followCopies(): void { this.#edits.followCopies(); }
  /**
   * Makes each managed field have its desired value. A managed field with no desired value is cleared, and a field
   * that is not managed does not change. Without `managed`, the fields given are managed.
   */
  converge(key: Key, desired: Readonly<Record<string, FieldInput | Pending | null>>, options?: ConvergeOptions): void {
    this.#edits.converge(key, desired, options);
  }
  /** Sets a field for a secret to a token. Only the driver gets the value, from the resolver in `secrets`. */
  secret(key: Key, path: FieldPath, token: SecretToken): void { this.#edits.secret(key, path, token); }
}

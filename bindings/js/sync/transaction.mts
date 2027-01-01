// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A transaction and a prepared transaction, for the sync entry.

import { block, native, nothing } from "../adaptor/call.mjs";
import type { DeviceHandle, DraftHandle, PreparedHandle, RawDraft, RawPrepared } from "../adaptor/host.mjs";
import type { Key } from "../adaptor/key.mjs";
import { previewOf } from "../adaptor/preview.mjs";
import type { Preview } from "../adaptor/preview.mjs";
import { statusOf } from "../adaptor/run.mjs";
import type { RunStatus, SyncOptions } from "../adaptor/run.mjs";
import { DraftFacts, editsOf } from "../adaptor/transaction.mjs";
import type {
  Activation, ConvergeOptions, Edits, FieldInput, FieldPath, Pending,
} from "../adaptor/transaction.mjs";
import { made, onlyLibrary } from "../internal.mjs";
import type { SecretToken } from "../secret/index.mjs";
import { outcomeOf, runOf } from "./run.mjs";
import type { Outcome, Run } from "./run.mjs";

let preparedOf: (raw: RawPrepared) => Prepared;

/**
 * A transaction that ran each step before its switch, and holds its locks. The handle renews the locks until
 * `commit`, `stop`, `close` or the hold limit. A commit or a stop uses the handle up. A second use gives
 * `bigip.prepare.done`, a `ConflictError`. `using` closes it.
 */
export class Prepared implements Disposable {
  readonly #handle: PreparedHandle;
  #closed = false;
  /** The run. Its state is `prepared` until a commit or a stop. */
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

  /** Sends the switch, then waits for the outcome. A limit ends the wait only. */
  commit(options?: SyncOptions): Outcome {
    return block(options, (sync, call) => native().preparedCommit(sync, call, this.#handle), outcomeOf);
  }

  /** Aborts before the switch and gives up the locks. */
  stop(options?: SyncOptions): RunStatus {
    return block(options, (sync, call) => native().preparedStop(sync, call, this.#handle), statusOf);
  }

  /** Frees the handle. Without a commit or a stop, the locks expire, and the hold limit aborts the run. */
  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    native().close(this.#handle);
  }

  [Symbol.dispose](): void { this.close(); }
}

export let draftOf: (raw: RawDraft) => Draft;

/**
 * A change that the journal can hold: the edits of a `Transaction`, or a workload. `using` discards a draft without
 * a submit.
 */
export class Draft extends DraftFacts implements Disposable {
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
  load(options?: SyncOptions): void {
    block(options, (sync, call) => native().txLoad(sync, call, this.#handle), nothing);
  }

  /**
   * Compares each AS3 tenant with the device, and reads the baselines as `load` does. AS3 makes and removes objects of
   * its own for a comparison, and a protected input goes to the device. So the account needs permission to change it.
   */
  compare(options?: SyncOptions): void {
    block(options, (sync, call) => native().txCompare(sync, call, this.#handle), nothing);
  }

  /** Reads the footprint again and checks it. No effect. */
  qualify(options?: SyncOptions): Preview {
    return block(options, (sync, call) => native().txQualify(sync, call, this.#handle), previewOf);
  }

  /**
   * Finds the run that an earlier process made for the same change with this request ID, or null. It reads only the
   * journal, so it comes before `load`. A found run is then `tx.run`, and a commit sends nothing. It fails with
   * `bigip.request.reused` if that run has another device, owner or edits.
   */
  findRun(options?: SyncOptions): Run | null {
    return block(options, (sync, call) => native().txFindRun(sync, call, this.#handle),
      raw => (raw === null ? null : runOf(raw)));
  }

  /** Qualifies, admits with the request ID, and gives the run without a wait. */
  submit(options?: SyncOptions): Run {
    return block(options, (sync, call) => native().txSubmit(sync, call, this.#handle), runOf);
  }

  /** Submits, then waits for the outcome. A limit ends the wait; the run continues in `tx.run`. */
  commit(options?: SyncOptions): Outcome {
    return block(options, (sync, call) => native().txCommit(sync, call, this.#handle), outcomeOf);
  }

  /**
   * Locks, runs each step before the switch, and stops before it. The `Prepared` renews the locks until its commit,
   * its stop, its close or the hold limit.
   */
  prepare(options?: SyncOptions): Prepared {
    return block(options, (sync, call) => native().txPrepare(sync, call, this.#handle), preparedOf);
  }

  /** Discards a draft without a submit. After a submit, the run continues. */
  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    native().close(this.#handle);
  }

  [Symbol.dispose](): void { this.close(); }
}

export let transactionOf: (raw: RawDraft, device: DeviceHandle) => Transaction;

/** A draft of edits to objects. An edit does no I/O. */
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

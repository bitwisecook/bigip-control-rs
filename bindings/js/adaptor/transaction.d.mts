// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A transaction, the values of an edit, and a prepared transaction.

import type { SecretToken } from "../secret/index.mjs";
import type { AnyBigipError } from "./errors.mjs";
import type { Key } from "./key.mjs";
import type { Preview, StoredPreview } from "./preview.mjs";
import type { Outcome, Run, RunStatus, WaitOptions } from "./run.mjs";
import type { Value } from "./view.mjs";

/** A value of the program for an edit: a scalar, a list of scalars, or a value from a view. */
export type Scalar = string | number | bigint | boolean;
export type FieldInput = Scalar | readonly Scalar[] | Value;

/** A path of a field, such as `["members", "/Common/web1:80", "ratio"]`. */
export type FieldPath = string | readonly string[];

/** A value that another resource gives later, for `tx.converge`. Qualify refuses until a later edit gives it. */
export class Pending {
  constructor(source: string);
  readonly source: string;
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

/**
 * A transaction that ran each step before its switch, and holds its locks. The handle renews the locks until
 * `commit`, `stop`, `close` or the hold limit. A commit or a stop uses the handle up. A second use gives
 * `bigip.prepare.done`, a `ConflictError`. `await using` closes it.
 */
export class Prepared implements AsyncDisposable {
  private constructor();
  /** The run. Its state is `prepared` until a commit or a stop. */
  readonly run: Run;
  /** The qualified preview that the run prepared. */
  readonly preview: Preview;
  /** Sends the switch, then waits for the outcome. An abort ends the wait only. */
  commit(options?: WaitOptions): Promise<Outcome>;
  /** Aborts before the switch and gives up the locks. */
  stop(options?: WaitOptions): Promise<RunStatus>;
  /** Frees the handle. Without a commit or a stop, the locks expire, and the hold limit aborts the run. */
  close(): Promise<void>;
  [Symbol.asyncDispose](): Promise<void>;
}

/**
 * A change that the journal can hold: the edits of a `Transaction`, or a workload. `await using` discards a draft without
 * a submit.
 */
export class Draft implements AsyncDisposable {
  protected constructor();
  /** The request ID. A second submit with it finds the same run. */
  readonly requestId: string;
  /** The run, from admission or from `findRun`, or null before it. No I/O. */
  readonly run: Run | null;
  /** The stored form of the preview, with no secret. `device.restore(stored)` gives the draft again. */
  stored(): StoredPreview;
  /** The pure preview. It does no I/O. */
  preview(): Preview;
  /** Every reason why the end result of the edits is not valid. Pure. */
  check(): readonly AnyBigipError[];
  /**
   * Accepts the steps that have no inverse, which `preview().irreversible` lists. Without this, `submit` and `commit`
   * refuse them with `bigip.qualify.irreversible`. No I/O.
   */
  acceptIrreversible(): void;
  /** Refuses every step that has no inverse, also after an accept, with `bigip.call.irreversible`. No I/O. */
  forbidIrreversible(): void;
  /**
   * Accepts an ordered plan: a change that no single driver carries runs as the groups that `preview().groups` lists,
   * each in its own native transaction. Without this, `submit`, `commit` and `prepare` refuse it with
   * `bigip.plan.ordered`. No I/O.
   */
  acceptOrdered(): void;
  /** Reads the baseline of each object that the edits name. */
  load(options?: WaitOptions): Promise<void>;
  /** Reads the footprint again and checks it. No effect. */
  qualify(options?: WaitOptions): Promise<Preview>;
  /**
   * Finds the run that an earlier process made for the same change with this request ID, or null. It reads only the
   * journal, so it comes before `load`. A found run is then `tx.run`, and a commit sends nothing. It rejects with
   * `bigip.request.reused` if that run has another device, owner or edits.
   */
  findRun(options?: WaitOptions): Promise<Run | null>;
  /** Qualifies, admits with the request ID, and gives the run without a wait. */
  submit(options?: WaitOptions): Promise<Run>;
  /** Submits, then waits for the outcome. An abort ends the wait; the run continues in `tx.run`. */
  commit(options?: WaitOptions): Promise<Outcome>;
  /**
   * Locks, runs each step before the switch, and stops before it. The `Prepared` renews the locks until its commit,
   * its stop, its close or the hold limit.
   */
  prepare(options?: WaitOptions): Promise<Prepared>;
  /** Sets how long a prepared transaction waits for the program before it aborts, in seconds. No I/O. */
  setHoldLimit(seconds: number | bigint): void;
  /** Discards a draft without a submit. After a submit, the run continues. */
  close(): Promise<void>;
  [Symbol.asyncDispose](): Promise<void>;
}

/** A draft of edits to objects. */
export class Transaction extends Draft {
  private constructor();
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
  activation(key: Key, mode: "copy" | "in-place"): void;
  /**
   * Makes each managed field have its desired value. A managed field with no desired value is cleared, and a field
   * that is not managed does not change. Without `managed`, the fields given are managed.
   */
  converge(key: Key, desired: Readonly<Record<string, FieldInput | Pending | null>>,
    options?: { managed?: readonly string[] | null | undefined }): void;
  /** Sets a field for a secret to a token. Only the driver gets the value, from the resolver of the providers. */
  secret(key: Key, path: FieldPath, token: SecretToken): void;
}

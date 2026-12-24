// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A transaction, the pending value of an edit, and a prepared transaction.

import { SecretToken } from "../secret/secret.mjs";
import { optionsOf } from "../internal.mjs";
import { asyncDispose, dispose, io, native, path, unwrap } from "./call.mjs";
import { argumentError, makeError, rangeError } from "./errors.mjs";
import { keyBrand, keyOf, keyTexts } from "./key.mjs";
import { Preview } from "./preview.mjs";
import { Outcome, Run, status } from "./run.mjs";

/** A value of the program as the native module reads it. A value from a view is also accepted. */
function plain(value) {
  if (value instanceof Pending) throw argumentError("give a Pending value to converge, or use tx.pending");
  if (Array.isArray(value)) return value.map(plain);
  if (value !== null && typeof value === "object" && typeof value.type === "string") {
    return value.type === "list" ? value.items.map(plain) : value.value;
  }
  return value;
}

/** A value that another resource gives later, for `tx.converge`. Qualify refuses until a later edit gives it. */
export class Pending {
  /** @param {string} source What gives the value, such as `the cloud address`. */
  constructor(source) {
    if (typeof source !== "string") throw argumentError("the source of a pending value is text");
    this.source = source;
    Object.freeze(this);
  }
}

/**
 * A transaction that ran each step before its switch, and holds its locks. The handle renews the locks until
 * `commit`, `stop`, `close` or the hold limit. A commit or a stop uses the handle up. A second use gives
 * `bigip.prepare.done`.
 */
export class Prepared {
  #handle;
  #sync;
  #closed = false;

  constructor(token, [handle, run, preview], sync) {
    if (token !== keyBrand) throw argumentError("a prepared transaction comes from tx.prepare()");
    this.#handle = handle;
    this.#sync = sync;
    /** The run. Its state is `prepared` until a commit or a stop. @readonly */
    this.run = run === null ? null : new Run(keyBrand, run, sync);
    /** The qualified preview that the run prepared. @readonly */
    this.preview = preview === null ? null : new Preview(preview);
    Object.freeze(this);
  }

  /** Sends the switch, then waits for the outcome. An abort or a limit ends the wait only. */
  commit(options) {
    const outcome = raw => new Outcome(keyBrand, raw, this.#sync);
    const result = io(this.#sync, options, (sync, call) => native().preparedCommit(sync, call, this.#handle));
    return this.#sync ? outcome(result) : result.then(outcome);
  }

  /** Aborts before the switch and gives up the locks. */
  stop(options) {
    const result = io(this.#sync, options, (sync, call) => native().preparedStop(sync, call, this.#handle));
    return this.#sync ? status(result) : result.then(status);
  }

  /** Frees the handle. Without a commit or a stop, the locks expire, and the hold limit aborts the run. */
  close() {
    if (!this.#closed) {
      this.#closed = true;
      native().close(this.#handle);
    }
    return this.#sync ? undefined : Promise.resolve();
  }
}

/**
 * A change that the journal can hold: the edits of a `Transaction`, or a workload. `device.transaction`,
 * `device.restore` and the methods of `device.workloads` give it. `await using` discards a draft without a submit.
 */
export class Draft {
  #handle;
  #sync;
  #closed = false;

  constructor(token, [handle, requestId], sync) {
    if (token !== keyBrand) throw argumentError("use device.transaction(), device.restore(stored) or device.workloads");
    this.#handle = handle;
    this.#sync = sync;
    /** The request ID. A second submit with it finds the same run. @readonly */
    this.requestId = requestId;
  }

  /** The run, from admission or from `findRun`, or null before it. No I/O. */
  get run() {
    const raw = native().txRun(this.#handle);
    return raw === null ? null : new Run(keyBrand, raw, this.#sync);
  }

  /** The stored form of the preview, with no secret. `device.restore(stored)` gives the transaction again. */
  stored() { return JSON.parse(unwrap(native().txStored(this.#handle))); }
  /** The pure preview. It does no I/O. */
  preview() { return new Preview(unwrap(native().txPreview(this.#handle))); }
  /** Every reason why the end result of the edits is not valid. Pure. */
  check() { return Object.freeze(unwrap(native().txCheck(this.#handle)).map(problem => makeError(problem))); }

  /**
   * Accepts the steps that have no inverse, which `preview().irreversible` lists. Without this, `submit` and `commit`
   * refuse them with `bigip.qualify.irreversible`. No I/O.
   */
  acceptIrreversible() { unwrap(native().txAcceptIrreversible(this.#handle)); }
  /** Refuses every step that has no inverse, also after an accept, with `bigip.call.irreversible`. No I/O. */
  forbidIrreversible() { unwrap(native().txForbidIrreversible(this.#handle)); }
  /**
   * Accepts an ordered plan: a change that no single driver carries runs as the groups that `preview().groups` lists,
   * each in its own native transaction. Without this, `submit`, `commit` and `prepare` refuse it with
   * `bigip.plan.ordered`. No I/O.
   */
  acceptOrdered() { unwrap(native().txAcceptOrdered(this.#handle)); }

  /** Reads the baseline of each object that the edits name. */
  load(options) {
    const result = io(this.#sync, options, (sync, call) => native().txLoad(sync, call, this.#handle));
    return this.#sync ? undefined : result.then(() => undefined);
  }

  /** Reads the footprint again and checks it. No effect. */
  qualify(options) {
    const result = io(this.#sync, options, (sync, call) => native().txQualify(sync, call, this.#handle));
    return this.#sync ? new Preview(result) : result.then(raw => new Preview(raw));
  }

  /**
   * Finds the run that an earlier process made for the same change with this request ID, or null. It reads only the
   * journal, so it comes before `load`. A found run is then `tx.run`, and a commit sends nothing. It fails with
   * `bigip.request.reused` if that run has another device, owner or edits.
   */
  findRun(options) {
    const run = raw => raw === null ? null : new Run(keyBrand, raw, this.#sync);
    const result = io(this.#sync, options, (sync, call) => native().txFindRun(sync, call, this.#handle));
    return this.#sync ? run(result) : result.then(run);
  }

  /** Qualifies, admits with the request ID, and gives the run without a wait. */
  submit(options) {
    const run = raw => new Run(keyBrand, raw, this.#sync);
    const result = io(this.#sync, options, (sync, call) => native().txSubmit(sync, call, this.#handle));
    return this.#sync ? run(result) : result.then(run);
  }
  /**
   * Locks, runs each step before the switch, and stops before it. It gives a `Prepared`, which renews the locks until
   * its commit, its stop, its close or the hold limit.
   */
  prepare(options) {
    const prepared = raw => new Prepared(keyBrand, raw, this.#sync);
    const result = io(this.#sync, options, (sync, call) => native().txPrepare(sync, call, this.#handle));
    return this.#sync ? prepared(result) : result.then(prepared);
  }

  /**
   * Sets how long a prepared transaction waits for the program before it aborts, in milliseconds. The library counts
   * whole seconds, and a part of a second counts as one. No I/O.
   */
  setHoldLimitMs(milliseconds) {
    if (typeof milliseconds !== "number") throw argumentError("a hold limit is a number of milliseconds");
    if (!(milliseconds >= 0 && Number.isSafeInteger(Math.ceil(milliseconds)))) {
      throw rangeError("a hold limit is a number of milliseconds from 0");
    }
    unwrap(native().txSetHoldLimit(this.#handle, Math.ceil(milliseconds / 1000)));
  }

  /** Submits, then waits for the outcome. An abort or a limit ends the wait; the run continues in `tx.run`. */
  commit(options) {
    const outcome = raw => new Outcome(keyBrand, raw, this.#sync);
    const result = io(this.#sync, options, (sync, call) => native().txCommit(sync, call, this.#handle));
    return this.#sync ? outcome(result) : result.then(outcome);
  }

  /** Discards a draft without a submit. After a submit, the run continues. */
  close() {
    if (!this.#closed) {
      this.#closed = true;
      native().close(this.#handle);
    }
    return this.#sync ? undefined : Promise.resolve();
  }
}

Draft.prototype[asyncDispose] = function () { return Promise.resolve(this.close()); };
Draft.prototype[dispose] = function () { this.close(); };

/** A draft of edits to objects. An edit does no I/O. */
export class Transaction extends Draft {
  #handle;
  #device;

  constructor(token, raw, device, sync) {
    super(token, raw, sync);
    this.#handle = raw[0];
    this.#device = device;
  }

  #edit(name, key, ...rest) {
    unwrap(native()[name](this.#handle, this.#device, keyTexts(keyOf(key)), ...rest));
  }

  /** Sets a field, such as `["members", "/Common/web1:80", "ratio"]`. Null is not a value: use `clear`. */
  set(key, fieldPath, value) { this.#edit("txSet", key, path(fieldPath), plain(value)); }
  /** Gives a field back its default. */
  clear(key, fieldPath) { this.#edit("txClear", key, path(fieldPath)); }
  /** A value that another resource gives later. Qualify refuses until a later edit gives it. */
  pending(key, fieldPath, source) { this.#edit("txPending", key, path(fieldPath), String(source)); }

  /** Creates an object with these fields. */
  add(key, fields) {
    this.#edit("txAdd", key, Object.entries(fields).map(([name, value]) => [name, plain(value), null]));
  }

  /** Deletes an object. */
  delete(key) { this.#edit("txDelete", key); }

  /**
   * Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes into effect: `copy` or
   * `in-place`. With `in-place` the store and the apply run before the switch, and `preview().inPlace` lists the
   * owner. No I/O.
   */
  activation(key, mode) { this.#edit("txActivation", key, String(mode)); }

  /**
   * Makes each managed field have its desired value. A managed field with no desired value is cleared, and a field
   * that is not managed does not change. Without `managed`, the fields given are managed.
   */
  converge(key, desired, options) {
    const { managed } = optionsOf(options, ["managed"]);
    const fields = Object.entries(desired).map(([name, value]) => value instanceof Pending
      ? [name, null, value.source] : [name, plain(value), null]);
    this.#edit("txConverge", key, fields, managed === undefined || managed === null ? null : path(managed));
  }

  /** Sets a field for a secret to a token. Only the driver gets the value, from the resolver in `secrets`. */
  secret(key, fieldPath, token) {
    if (!(token instanceof SecretToken)) throw argumentError("expected a SecretToken");
    this.#edit("txSecret", key, path(fieldPath), token.secret, token.source, token.version);
  }
}

Prepared.prototype[asyncDispose] = function () { return Promise.resolve(this.close()); };
Prepared.prototype[dispose] = function () { this.close(); };

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A durable run, its status and its outcome.

import { io, native } from "./call.mjs";
import { argumentError, makeError } from "./errors.mjs";
import { keyBrand } from "./key.mjs";

/** The status of a run, from the journal. */
export function status(raw) {
  const cause = raw.cause === null ? null : makeError(raw.cause);
  return Object.freeze({ id: raw.id, state: raw.state, attempts: raw.attempts, cause });
}

/** A durable run. `adaptor.run(id)` finds it from another process. */
export class Run {
  #handle;
  #sync;

  constructor(token, [handle, id], sync) {
    if (token !== keyBrand) throw argumentError("a run comes from a transaction or adaptor.run(id)");
    this.#handle = handle;
    this.#sync = sync;
    /** Run ID. @readonly */
    this.id = id;
    Object.freeze(this);
  }

  /** The status. It reads only the journal. */
  status(options) {
    const result = io(this.#sync, options, (sync, call) => native().runStatus(sync, call, this.#handle));
    return this.#sync ? status(result) : result.then(status);
  }

  /** Continues the run until it has an outcome or is in doubt. An abort or a limit ends the wait only. */
  outcome(options) {
    const outcome = raw => new Outcome(keyBrand, raw, this.#sync);
    const result = io(this.#sync, options, (sync, call) => native().runOutcome(sync, call, this.#handle));
    return this.#sync ? outcome(result) : result.then(outcome);
  }

  /** Asks the core to stop the run at the next safe point. */
  stop(options) {
    const result = io(this.#sync, options, (sync, call) => native().runStop(sync, call, this.#handle));
    return this.#sync ? status(result) : result.then(status);
  }
}

/** The outcome of a run. The device has the values of the change: a failure is an error, and not an outcome. */
export class Outcome {
  #handle;
  #sync;
  #run;

  constructor(token, [handle, committed, attempt], sync) {
    if (token !== keyBrand) throw argumentError("an outcome comes from a run");
    this.#handle = handle;
    this.#sync = sync;
    /** `committed`, or `satisfied`: the device has the values, and no evidence shows that this run made them. @readonly */
    this.state = committed ? "committed" : "satisfied";
    /** True when the state is `committed`. False is not a failure. @readonly */
    this.committed = committed;
    /** Attempt that committed, or null. @readonly */
    this.attempt = attempt;
  }

  /** The run of the outcome. */
  get run() {
    if (this.#run === undefined) {
      const raw = native().outcomeRun(this.#handle);
      this.#run = raw === null ? null : new Run(keyBrand, raw, this.#sync);
    }
    return this.#run;
  }

  /** Accepts the steps of the revert that have no inverse. Without this, `revert` refuses them. */
  acceptIrreversible() { native().outcomeAcceptIrreversible(this.#handle); }
  /** Refuses every step of the revert that has no inverse, also after an accept. */
  forbidIrreversible() { native().outcomeForbidIrreversible(this.#handle); }
  /** Accepts a revert that runs as ordered groups. */
  acceptOrdered() { native().outcomeAcceptOrdered(this.#handle); }

  /** A new transaction that restores the values before the run, and its outcome. */
  revert(options) {
    const outcome = raw => new Outcome(keyBrand, raw, this.#sync);
    const result = io(this.#sync, options, (sync, call) => native().outcomeRevert(sync, call, this.#handle));
    return this.#sync ? outcome(result) : result.then(outcome);
  }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The front door: `Adaptor.open`, then `adaptor.device(authority)`. The package exports it through
// adaptor/index.mjs (Promises) and sync/index.mjs (sync results, for Node scripts). The two forms have the same
// classes here: `#sync` selects the form. This module has no import of Node, so that the browser can load it.

import { frozen } from "../internal.mjs";
import { SecretToken } from "../secret/secret.mjs";
import { bindingError, makeError } from "./errors.mjs";

let host = null;

/** Node.js gives the native module and the functions that call the program. adaptor/native.mjs calls this. */
export function bindHost(value) { host ??= value; }

function native() {
  if (host === null) {
    throw bindingError("unsupported", "bigip.call.no-native",
      "the front door needs Node.js and the native module: import bigip-control or bigip-control/sync");
  }
  return host.native();
}

/** Gives the value of [error, value], or throws the error of its class. */
function unwrap(result) {
  const [error, value] = result;
  if (error !== null) throw makeError(error);
  return value;
}

/**
 * The wait of an async call, with its own call of the library. An abort cancels the call and rejects with
 * `signal.reason` at once. Before the admission the request ends: nothing is sent, and there is no run. After it, only
 * the wait ends, and the run continues. The native module frees the call after the library returns.
 */
function waited(start, signal) {
  if (signal?.aborted) return Promise.reject(signal.reason);
  let call, settled;
  try {
    call = native().callNew(0);
    settled = Promise.resolve(start(false, call)).then(unwrap);
  } catch (error) {
    return Promise.reject(error);
  }
  if (!signal) return settled;
  return new Promise((resolve, reject) => {
    const abort = () => {
      native().callCancel(call);
      reject(signal.reason);
    };
    signal.addEventListener("abort", abort, { once: true });
    settled.then(resolve, reject).finally(() => signal.removeEventListener("abort", abort));
  });
}

function limit(timeout) {
  if (timeout === undefined || timeout === null) return 0;
  if (typeof timeout !== "number" || !(timeout >= 0) || timeout > 0xffffffff) {
    throw new RangeError("timeout is a number of milliseconds from 0");
  }
  return timeout;
}

/**
 * One call with I/O. `start(sync, call)` gives it to the native module, with a call of the library or null. The async
 * form gives a Promise and takes `{ signal }`. The sync form waits, and takes `{ timeout }` in milliseconds: the limit
 * of its call, which counts from now. Without a limit, it has no call.
 */
function io(sync, options, start) {
  if (!sync) return waited(start, options?.signal);
  const timeout = limit(options?.timeout);
  return unwrap(start(true, timeout > 0 ? native().callNew(timeout) : null));
}

function path(value) {
  const list = typeof value === "string" ? [value] : [...value];
  if (!list.every(part => typeof part === "string")) throw new TypeError("a path is a string or an array of strings");
  return list;
}

/** A value of the program as the native module reads it. A value from a view is also accepted. */
function plain(value) {
  if (value instanceof Pending) throw new TypeError("give a Pending value to converge, or use tx.pending");
  if (Array.isArray(value)) return value.map(plain);
  if (value !== null && typeof value === "object" && typeof value.type === "string") {
    return value.type === "list" ? value.items.map(plain) : value.value;
  }
  return value;
}

const keyBrand = Symbol("key");

/** The key of an object: its kind in catalogue form, such as `ltm/pool`, and its full name. */
export class Key {
  #kind;
  #name;

  /** Use `device.key(kind, path)`. */
  constructor(token, kind, name) {
    if (token !== keyBrand) throw new TypeError("use device.key(kind, path) to make a key");
    this.#kind = kind;
    this.#name = name;
    Object.freeze(this);
  }

  /** True for a key that the library made. */
  static isKey(value) { return value !== null && typeof value === "object" && #kind in value; }

  /** Catalogue kind, such as `ltm/pool`. */
  get kind() { return this.#kind; }
  /** Full name, such as `/Common/web`. */
  get name() { return this.#name; }
  /** True if the other key names the same object. */
  equals(other) { return Key.isKey(other) && other.kind === this.#kind && other.name === this.#name; }
  toString() { return `${this.#kind} ${this.#name}`; }
  toJSON() { return { kind: this.#kind, name: this.#name }; }
}

function keyOf(value) {
  if (!Key.isKey(value)) throw new TypeError("expected a Key from device.key(kind, path)");
  return value;
}

const lookupName = key => `${key.kind}\u0000${key.name}`;

/** A value that another resource gives later, for `tx.converge`. Qualify refuses until a later edit gives it. */
export class Pending {
  /** @param {string} source What gives the value, such as `the cloud address`. */
  constructor(source) {
    if (typeof source !== "string") throw new TypeError("the source of a pending value is text");
    this.source = source;
    Object.freeze(this);
  }
}

const noDifferences = new Map();

/** The facts about one object from one source. It never changes, and access does no I/O. */
export class ObservedObject {
  /** `differences` has the differences of each key, from the view. */
  constructor(raw, differences = noDifferences) {
    /** @readonly */
    this.key = new Key(keyBrand, raw.kind, raw.name);
    /** Source of the facts, such as `rest` or `archive`. @readonly */
    this.source = raw.source;
    /** `present`, `absent`, or `unknown` if no source can tell. @readonly */
    this.presence = raw.presence;
    /** Revision of the object, or null. @readonly */
    this.revision = raw.revision;
    /** Each field that the source gave, by catalogue name. @readonly */
    this.fields = new ReadonlyMap(raw.fields.map(field => [field.name, frozen(field)]));
    /** Parts, such as the members of a pool, by name. @readonly */
    this.parts = new ReadonlyMap(raw.parts.map(([name, part]) => [name, new ObservedObject(part, differences)]));
    /**
     * The driver of each field that another driver of the device gave, because the driver of `source` does not give
     * it. @readonly
     */
    this.sources = new ReadonlyMap(raw.sources ?? []);
    /**
     * Each field that another driver gives with a different value: each `{ source, field }`, with the driver and its
     * value. The field keeps the value of the first driver. @readonly
     */
    this.differences = differences.get(lookupName(this.key)) ?? new ReadonlyMap([]);
    Object.freeze(this);
  }

  /** A field by catalogue name. A field that the source did not give is `unread`. */
  field(name) { return this.fields.get(name) ?? Object.freeze({ name, state: "unread" }); }
  /** The driver that gave a field: `source`, or another driver of the device. */
  sourceOf(name) { return this.sources.get(name) ?? this.source; }
}

/**
 * The differences of a view, one for each field of each key. The library gives one entry for each other driver of
 * each field, in order, so the entries of one field are next to each other.
 */
function sourceDifferences(raw) {
  const list = [];
  for (const entry of raw ?? []) {
    const other = Object.freeze({ source: entry.source, field: frozen(entry.other) });
    const last = list.at(-1);
    if (last !== undefined && last.key.kind === entry.kind && last.key.name === entry.name
      && last.field === entry.field) {
      last.others.push(other);
      continue;
    }
    list.push({
      key: new Key(keyBrand, entry.kind, entry.name),
      field: entry.field,
      kept: entry.kept === null ? null : frozen(entry.kept),
      source: entry.keptSource,
      others: [other],
    });
  }
  return Object.freeze(list.map(difference => {
    Object.freeze(difference.others);
    return Object.freeze(difference);
  }));
}

const sealed = new WeakSet();

/** A map that cannot change. */
class ReadonlyMap extends Map {
  constructor(entries) {
    super(entries);
    sealed.add(this);
    Object.freeze(this);
  }

  set(key, value) {
    if (sealed.has(this)) throw new TypeError("a view cannot change");
    return super.set(key, value);
  }

  delete() { throw new TypeError("a view cannot change"); }
  clear() { throw new TypeError("a view cannot change"); }
}

/** The native view of a View from a load, or null. */
let nativeView;

/**
 * A loaded view. It never changes, and access does no I/O. Iteration gives each object in key order. A view from a
 * load also keeps the native view, for the `expected` of `device.adopt`.
 */
export class View {
  #objects;
  #differences;
  #handle;

  static {
    nativeView = view => view.#handle;
  }

  constructor(raw) {
    this.#handle = raw.handle ?? null;
    /** @readonly */
    this.authority = raw.authority;
    this.#differences = sourceDifferences(raw.differences);
    const byKey = new Map();
    for (const difference of this.#differences) {
      const name = lookupName(difference.key);
      if (!byKey.has(name)) byKey.set(name, []);
      byKey.get(name).push([difference.field, difference.others]);
    }
    const differences = new Map([...byKey].map(([name, fields]) => [name, new ReadonlyMap(fields)]));
    const objects = raw.observations.map(observed => new ObservedObject(observed, differences));
    this.#objects = new Map(objects.map(observed => [lookupName(observed.key), observed]));
    Object.freeze(this);
  }

  /** Number of objects. */
  get size() { return this.#objects.size; }
  /** The object of a key, or undefined if the view does not have it. */
  get(key) { return this.#objects.get(lookupName(keyOf(key))); }
  /** True if the view has the object of the key. */
  has(key) { return this.#objects.has(lookupName(keyOf(key))); }
  /** The keys, in key order. */
  keys() { return [...this.#objects.values()].map(observed => observed.key); }
  /** The objects, in key order. */
  values() { return [...this.#objects.values()]; }
  [Symbol.iterator]() { return this.#objects.values(); }
  /**
   * Each field that two drivers of the device give with different values, in key order, the parts after their
   * object: `{ key, field, kept, source, others }`. The view keeps the value of `source`, the first driver in the
   * order of the profile.
   */
  differences() { return this.#differences; }
}

/**
 * An ownership claim of one object, in the journal of the adaptor. `device.adopt`, `device.claims` and
 * `device.relinquish` give it. It never changes.
 */
export class Claim {
  /** Use `device.adopt`, `device.claims` or `device.relinquish`. */
  constructor(token, raw) {
    if (token !== keyBrand) throw new TypeError("use device.adopt(keys, options) or device.claims(keys)");
    /** Authority of the device. @readonly */
    this.authority = raw.authority;
    /** Key of the object. @readonly */
    this.key = new Key(keyBrand, raw.kind, raw.name);
    /** Owner, such as an application. @readonly */
    this.owner = raw.owner;
    /** Fields that the owner manages. Empty for the full object. @readonly */
    this.managed = Object.freeze([...raw.managed]);
    /** Revision of the object at the adoption, or null. @readonly */
    this.revision = raw.revision;
    /** Digest of the object at the adoption. @readonly */
    this.digest = raw.digest;
    /** Who adopted it. @readonly */
    this.actor = raw.actor;
    /** Approval of the adoption, such as a change ticket. @readonly */
    this.approval = raw.approval;
    /** Seconds since 1970 of the adoption. @readonly */
    this.at = raw.at;
    Object.freeze(this);
  }

  /** True if the other claim has the same values. */
  equals(other) {
    return other instanceof Claim && this.key.equals(other.key) && this.authority === other.authority
      && this.owner === other.owner && this.managed.length === other.managed.length
      && this.managed.every((field, i) => field === other.managed[i]) && this.revision === other.revision
      && this.digest === other.digest && this.actor === other.actor && this.approval === other.approval
      && this.at === other.at;
  }

  toString() { return `${this.key} owner=${this.owner}`; }
}

const claimOf = raw => raw === null ? null : new Claim(keyBrand, raw);

/** A preview: the changes, the units and the blockers. It never changes. */
export class Preview {
  #json;

  constructor(raw) {
    const json = raw.json ? JSON.parse(raw.json) : {};
    this.#json = json;
    /** Digest that a stored preview and an approval name. @readonly */
    this.digest = raw.digest;
    /** True when nothing blocks the change. @readonly */
    this.ready = raw.ready;
    /** Each change. @readonly */
    this.changes = frozen(raw.changes);
    /** Each reason that blocks the change. @readonly */
    this.blockers = Object.freeze(raw.blockers.map(blocker => makeError(blocker)));
    /** Each step that has no inverse: `{ code, target, reason }`. A commit refuses it until an accept. @readonly */
    this.irreversible = frozen((json.irreversible ?? []).map(({ code, target, reason }) => ({ code, target, reason })));
    /** Each owner that traffic uses and that changes in place, before the switch: `{ target, reason }`. @readonly */
    this.inPlace = frozen((json.in_place ?? []).map(({ target, reason }) => ({ target, reason })));
    /** The units of the change. @readonly */
    this.units = frozen(json.units ?? []);
    /** What the change needs. @readonly */
    this.requirements = frozen(json.requirements ?? []);
    /**
     * The ordered groups, each `{ driver, keys }`: empty when one driver carries the whole change as one switch. A
     * commit refuses groups until an accept. @readonly
     */
    this.groups = Object.freeze((raw.groups ?? []).map(group => Object.freeze({
      driver: group.driver,
      keys: Object.freeze(group.keys.map(([kind, name]) => new Key(keyBrand, kind, name))),
    })));
    Object.freeze(this);
  }

  /** The whole preview, as the library gives it. */
  toJSON() { return structuredClone(this.#json); }
}

function status(raw) { return Object.freeze({ id: raw.id, state: raw.state, attempts: raw.attempts }); }

/** A durable run. `adaptor.run(id)` finds it from another process. */
export class Run {
  #handle;
  #sync;

  constructor(token, [handle, id], sync) {
    if (token !== keyBrand) throw new TypeError("a run comes from a transaction or adaptor.run(id)");
    this.#handle = handle;
    this.#sync = sync;
    /** Run ID. @readonly */
    this.id = id;
    Object.freeze(this);
  }

  /** The status. It reads only the journal. */
  status(options) {
    return io(this.#sync, options, (sync, call) => native().runStatus(sync, call, this.#handle));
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
    if (token !== keyBrand) throw new TypeError("a prepared transaction comes from tx.prepare()");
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

/** The outcome of a run. */
export class Outcome {
  #handle;
  #sync;
  #run;

  constructor(token, [handle, committed, attempt], sync) {
    if (token !== keyBrand) throw new TypeError("an outcome comes from a run");
    this.#handle = handle;
    this.#sync = sync;
    /** True when the run committed. False when the device already had the values. @readonly */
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

/** A transaction: a draft bound to a device and its journal. An edit does no I/O. */
export class Transaction {
  #handle;
  #device;
  #sync;
  #closed = false;

  constructor(token, [handle, requestId], device, sync) {
    if (token !== keyBrand) throw new TypeError("use device.transaction() or device.restore(stored)");
    this.#handle = handle;
    this.#device = device;
    this.#sync = sync;
    /** The request ID. A second submit with it finds the same run. @readonly */
    this.requestId = requestId;
  }

  #edit(name, key, ...rest) {
    const { kind, name: object } = keyOf(key);
    unwrap(native()[name](this.#handle, this.#device, kind, object, ...rest));
  }

  /** The run, from admission, or null before it. No I/O. */
  get run() {
    const raw = native().txRun(this.#handle);
    return raw === null ? null : new Run(keyBrand, raw, this.#sync);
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
  converge(key, desired, { managed } = {}) {
    const fields = Object.entries(desired).map(([name, value]) => value instanceof Pending
      ? [name, null, value.source] : [name, plain(value), null]);
    this.#edit("txConverge", key, fields, managed === undefined || managed === null ? null : path(managed));
  }

  /** Sets a field for a secret to a token. Only the driver gets the value, from the resolver of the providers. */
  secret(key, fieldPath, token) {
    if (!(token instanceof SecretToken)) throw new TypeError("expected a SecretToken");
    this.#edit("txSecret", key, path(fieldPath), token.secret, token.source, token.version);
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

  /** Sets how long a prepared transaction waits for the program before it aborts, in seconds. No I/O. */
  setHoldLimit(seconds) { unwrap(native().txSetHoldLimit(this.#handle, seconds)); }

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

/** A device of an adaptor. */
export class Device {
  #handle;
  #sync;

  constructor(token, handle, authority, sync) {
    if (token !== keyBrand) throw new TypeError("use adaptor.device(authority)");
    this.#handle = handle;
    this.#sync = sync;
    /** @readonly */
    this.authority = authority;
    Object.freeze(this);
  }

  /** The key of an object of a catalogue kind, such as `ltm/pool`. No I/O. */
  key(kind, objectPath) {
    const [canonical, name] = unwrap(native().deviceKey(this.#handle, String(kind), String(objectPath)));
    return new Key(keyBrand, canonical, name);
  }

  /** Loads objects into an immutable view: every object of `kind`, or the `keys`, and each link of `follow`. */
  load({ kind = null, keys = [], follow = [], whole = false, ...options } = {}) {
    const names = [...keys].map(key => [keyOf(key).kind, key.name]);
    const result = io(this.#sync, options, (sync, call) =>
      native().deviceLoad(sync, call, this.#handle, kind, names, path(follow), whole === true));
    return this.#sync ? new View(result) : result.then(raw => new View(raw));
  }

  /**
   * A transaction on the device. No I/O. With an `owner`, it changes objects for that owner: a claim of another owner
   * is a blocker. Without one, it changes only unclaimed objects.
   */
  transaction({ requestId = null, owner = null } = {}) {
    const raw = unwrap(native().deviceTransaction(this.#handle, requestId));
    if (owner !== null && owner !== undefined) {
      try {
        unwrap(native().txSetOwner(raw[0], String(owner)));
      } catch (error) {
        native().close(raw[0]);
        throw error;
      }
    }
    return new Transaction(keyBrand, raw, this.#handle, this.#sync);
  }

  /**
   * Records ownership claims of existing objects, with no change to their fields: the live revision, the `managed`
   * fields (none is the full object), the `actor` and the `approval`. With `expected`, a view of the review, each
   * object must be as that view read it. All claims are written, or none. It gives a `Claim` for each key.
   *
   * A `NotFoundError` (`bigip.adopt.absent`) is for an object that is not present, a `StaleError`
   * (`bigip.adopt.changed`) for an object that changed since `expected`, and a `ConflictError`
   * (`bigip.ownership.other`) for an object of another owner.
   */
  adopt(keys, { owner, actor, approval, managed = [], expected = null, ...options } = {}) {
    const names = [...keys].map(key => [keyOf(key).kind, key.name]);
    let view = null;
    if (expected !== null && expected !== undefined) {
      if (!(expected instanceof View)) throw new TypeError("expected is a View from device.load");
      view = nativeView(expected);
      if (view === null) throw new TypeError("expected is a View from device.load");
    }
    const claims = raw => Object.freeze(raw.map(claimOf));
    const result = io(this.#sync, options, (sync, call) =>
      native().deviceAdopt(sync, call, this.#handle, names, owner, path(managed), actor, approval, view));
    return this.#sync ? claims(result) : result.then(claims);
  }

  /** The `Claim` of each key, or null. It reads the journal only, with no I/O on the device. */
  claims(keys) {
    const names = [...keys].map(key => [keyOf(key).kind, key.name]);
    return Object.freeze(unwrap(native().deviceClaims(this.#handle, names)).map(claimOf));
  }

  /**
   * Ends the management of objects by their owner, and leaves the objects in place. It gives the `Claim` that ended
   * for each key. A `NotFoundError` (`bigip.ownership.none`) is for an object with no claim. It reads and writes the
   * journal only, with no I/O on the device.
   */
  relinquish(keys, { owner, actor, approval } = {}) {
    const names = [...keys].map(key => [keyOf(key).kind, key.name]);
    return Object.freeze(unwrap(native().deviceRelinquish(this.#handle, names, owner, actor, approval)).map(claimOf));
  }

  /** A transaction from the stored form of a preview. Qualify reads again. */
  restore(stored) {
    const text = typeof stored === "string" ? stored : JSON.stringify(stored);
    return new Transaction(keyBrand, unwrap(native().deviceRestore(this.#handle, text)), this.#handle, this.#sync);
  }
}

/** A device in memory with one pool, for tests. It never gives a secret back. */
export class FixtureDevice {
  #handle;

  constructor(token, handle) {
    if (token !== keyBrand) throw new TypeError("use FixtureDevice.withPool(pool, members)");
    this.#handle = handle;
    Object.freeze(this);
  }

  /** A device with one pool. `members` are `[name, ratio]`. */
  static withPool(pool, members) {
    return new FixtureDevice(keyBrand, unwrap(native().fixturePool(String(pool), [...members])));
  }

  /** A copy that verifies its transport, so that it carries secrets. */
  verified() { return new FixtureDevice(keyBrand, native().fixtureVerified(this.#handle)); }
  /** Adds an HTTP monitor. */
  addMonitor(name, interval) { return native().fixtureAddMonitor(this.#handle, String(name), interval); }
  /** The ratio of a member, or null. */
  ratio(pool, member) { return native().fixtureRatio(this.#handle, String(pool), String(member)); }
  /** True once a monitor has a password. */
  hasPassword(monitor) { return native().fixtureHasPassword(this.#handle, String(monitor)); }
  /**
   * Adds an access profile, applied, with a policy of two items: `<profile>_ent` with the caption `Start`, and
   * `<profile>_end` with `Allow`. A change of an item is an apply cycle, so with another change it makes a switch.
   */
  addPortal(profile) { return native().fixtureAddPortal(this.#handle, String(profile)); }
  /** Adds a virtual server that uses the profile, so traffic uses it. */
  serve(virtualServer, profile) { return native().fixtureServe(this.#handle, String(virtualServer), String(profile)); }
  /** Number of profiles of a virtual server. */
  virtualProfiles(virtualServer) { return native().fixtureVirtualProfiles(this.#handle, String(virtualServer)); }
  /** Number of lock and token data groups on the device. */
  get locks() { return native().fixtureLocks(this.#handle); }
  /** Number of commits. */
  get commits() { return native().fixtureCounts(this.#handle)[0]; }
  /** Number of requests that were not a GET. */
  get writes() { return native().fixtureCounts(this.#handle)[1]; }

  /**
   * Answers a request that the library gave to your driver, so that a test driver can give it to the fixture.
   * Return the result from `send`.
   */
  send(request) { return host.fixtureSend(this.#handle, request); }

  /** For Profile.rest. */
  get _handle() { return this.#handle; }
}

/** How the adaptor reaches one device. */
export class Profile {
  #parts;

  constructor(token, parts) {
    if (token !== keyBrand) {
      throw new TypeError("use Profile.rest(driver), Profile.tmsh(fixture), Profile.ordered(parts) or "
        + "Profile.archive(name, content)");
    }
    this.#parts = parts;
    Object.freeze(this);
  }

  /**
   * iControl REST through a driver: a `FixtureDevice`, a `CustomRestDriver`, an object with `send(request)` and
   * `verifiesTls`, or a function that sends one request.
   */
  static rest(driver) {
    if (driver instanceof FixtureDevice) return new Profile(keyBrand, ["fixture", driver]);
    if (typeof driver === "function") return new Profile(keyBrand, ["driver", driver, false]);
    const send = host?.senderOf?.(driver) ?? (typeof driver?.send === "function" ? driver.send.bind(driver) : null);
    if (send === null) throw new TypeError("a driver has send(request), or is a function");
    return new Profile(keyBrand, ["driver", send, driver.verifiesTls === true]);
  }

  /** tmsh of a `FixtureDevice`, for tests. */
  static tmsh(fixture) {
    if (!(fixture instanceof FixtureDevice)) throw new TypeError("Profile.tmsh takes a FixtureDevice");
    return new Profile(keyBrand, ["tmsh", fixture]);
  }

  /**
   * One device through more than one driver, in this order, such as
   * `Profile.ordered([Profile.rest(driver), Profile.tmsh(fixture)])`. A read uses the next driver only when the one
   * before it did not send. A write goes through the first driver that carries the whole change; when none does, it
   * runs as ordered groups, which need `tx.acceptOrdered()`. The parts are REST or tmsh only.
   */
  static ordered(parts) {
    const list = [...parts];
    if (!list.every(part => part instanceof Profile)) {
      throw new TypeError("each part of an ordered profile is a Profile");
    }
    if (list.some(part => part._parts[0] === "archive")) {
      throw bindingError("invalid", "bigip.profile.drivers", "an ordered profile has parts that are REST or tmsh only");
    }
    return new Profile(keyBrand, ["ordered", Object.freeze(list)]);
  }

  /** An archive (UCS or SCF) from bytes. It is read-only. */
  static archive(name, content) {
    if (!(content instanceof Uint8Array)) throw new TypeError("the content of an archive is a Uint8Array");
    return new Profile(keyBrand, ["archive", String(name), content]);
  }

  /** For Adaptor.open. */
  get _parts() { return this.#parts; }
}

/** The providers of an adaptor: the journal and the resolver of secrets. */
export class Providers {
  #journal;
  #secrets;

  constructor(token, journal, secrets) {
    if (token !== keyBrand) throw new TypeError("use Providers.inMemory() or Providers.journal(directory)");
    this.#journal = journal;
    this.#secrets = secrets;
    Object.freeze(this);
  }

  /** A journal in memory, which ends with the process. */
  static inMemory() { return new Providers(keyBrand, null, null); }
  /** A durable journal in a directory. */
  static journal(directory) { return new Providers(keyBrand, String(directory), null); }
  /** The same providers with a resolver of secrets: a `SecretResolver` or a function. */
  secrets(resolver) {
    if (typeof resolver !== "function" && typeof resolver?.resolve !== "function") {
      throw new TypeError("a resolver has resolve(lookup), or is a function");
    }
    return new Providers(keyBrand, this.#journal, resolver);
  }

  get _journal() { return this.#journal; }
  get _secrets() { return this.#secrets; }
}

/** The state of an open adaptor, for the Adaptor class of each form. */
export class OpenAdaptor {
  #handle;
  #sync;
  #closed = false;

  constructor(handle, sync) {
    this.#handle = handle;
    this.#sync = sync;
  }

  /** Opens an adaptor. Profiles are keyed by authority, in an object or a Map. */
  static open(profiles, { providers = null, signal, timeout } = {}, sync = false) {
    const entries = profiles instanceof Map ? [...profiles] : Object.entries(profiles ?? {});
    const list = entries.map(([authority, profile]) => {
      if (!(profile instanceof Profile)) {
        throw new TypeError("a profile comes from Profile.rest, Profile.tmsh, Profile.ordered or Profile.archive");
      }
      return [authority, ...nativeProfile(profile, sync)];
    });
    if (providers !== null && !(providers instanceof Providers)) throw new TypeError("expected Providers");
    let resolver = providers?._secrets ?? null;
    if (resolver !== null) {
      const resolve = typeof resolver === "function" ? resolver : resolver.resolve.bind(resolver);
      if (sync && isAsyncFunction(typeof resolver === "function" ? resolver : resolver.resolve)) {
        throw asyncInSync("resolver");
      }
      resolver = host?.resolver(resolve, sync) ?? null;
    }
    const journal = providers?._journal ?? null;
    return io(sync, { signal, timeout }, (form, call) =>
      native().adaptorOpen(form, call, list, journal, resolver));
  }

  /** The device of an authority. No I/O. */
  device(authority) {
    this.#check();
    return new Device(keyBrand, unwrap(native().adaptorDevice(this.#handle, String(authority))), String(authority),
      this.#sync);
  }

  /** Finds a run by its ID, from this or another process. */
  run(id, options) {
    this.#check();
    const run = raw => new Run(keyBrand, raw, this.#sync);
    const result = io(this.#sync, options, (sync, call) => native().adaptorRun(sync, call, this.#handle,
      String(id)));
    return this.#sync ? run(result) : result.then(run);
  }

  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  recover(options) {
    this.#check();
    const statuses = list => Object.freeze(list.map(status));
    const result = io(this.#sync, options, (sync, call) => native().adaptorRecover(sync, call, this.#handle));
    return this.#sync ? statuses(result) : result.then(statuses);
  }

  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  close() {
    if (!this.#closed) {
      this.#closed = true;
      native().close(this.#handle);
    }
  }

  #check() {
    if (this.#closed) throw bindingError("invalid", "bigip.adaptor.closed", "the adaptor is closed");
  }
}

/** A profile as the native module reads it: `[kind, a, b]`. An ordered profile has a list of them. */
function nativeProfile(profile, sync) {
  const [kind, a, b] = profile._parts;
  if (kind === "fixture" || kind === "tmsh") return [kind, a._handle, null];
  if (kind === "archive") return [kind, a, b];
  if (kind === "ordered") return [kind, a.map(part => nativeProfile(part, sync)), null];
  if (sync && isAsyncFunction(a)) throw asyncInSync("driver");
  return [kind, host?.driver(a, sync) ?? a, b];
}

function isAsyncFunction(value) {
  return typeof value === "function" && (value.constructor?.name === "AsyncFunction"
    || value.constructor?.name === "AsyncGeneratorFunction");
}

function asyncInSync(what) {
  return bindingError("unsupported", "bigip.call.async-in-sync",
    `the sync entry needs a sync ${what}: an async ${what} needs the event loop, which a sync call holds`);
}

/** Symbol.asyncDispose and Symbol.dispose, also on a Node.js that does not define them. */
export const asyncDispose = Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose");
export const dispose = Symbol.dispose ?? Symbol.for("nodejs.dispose");

Transaction.prototype[asyncDispose] = function () { return Promise.resolve(this.close()); };
Transaction.prototype[dispose] = function () { this.close(); };
Prepared.prototype[asyncDispose] = function () { return Promise.resolve(this.close()); };
Prepared.prototype[dispose] = function () { this.close(); };

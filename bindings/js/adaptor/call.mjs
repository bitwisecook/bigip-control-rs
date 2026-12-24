// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// One call of the library: the host that gives the native module, and the async and the sync form of a call with
// I/O. The package exports the classes of the adaptor through adaptor/index.mjs (Promises) and sync/index.mjs (sync
// results, for Node scripts). The two forms have the same classes: `#sync` selects the form. These modules have no
// import of Node, so that the browser can load them.

import { argumentError, localError, makeError, rangeError } from "./errors.mjs";
import { optionsOf } from "../internal.mjs";

/** The host of Node.js, or null. */
export let host = null;

/** Node.js gives the native module and the functions that call the program. adaptor/native.mjs calls this. */
export function bindHost(value) { host ??= value; }

/** The `invoke` export of the WebAssembly module, or null. */
let webAssembly = null;

/** The browser package gives the WebAssembly module. */
export function bindWebAssembly(invoke) { webAssembly = invoke; }

/** One request of the binding protocol, as JSON. */
export function envelope(operation, input) { return JSON.stringify({ version: 1, operation, input }); }

/**
 * The result of a reply of the binding protocol, or the error of its class. `failure` is of `programFailed`.
 * `delivery` is for an error that does not say how far the request came.
 */
export function openEnvelope(reply, failure, delivery = "not-sent") {
  const { version, result, error } = JSON.parse(reply);
  if (version !== 1 || (result === undefined) === (error === undefined)) {
    throw makeError({ class: "internal", code: "bigip.protocol.internal", message: "the reply of the library is not valid",
      delivery: "maybe-delivered" });
  }
  if (error) throw makeError({ record: { ...error, delivery: error.delivery ?? delivery } }, failure ? { cause: failure.error } : undefined);
  return result;
}

/** The reply to one request that needs no device, both as the JSON text of the binding protocol. No I/O. */
export const respond = request => (webAssembly === null ? unwrap(native().invoke(request)) : webAssembly(request));

/** Runs one operation that needs no device, in this process, and gives its result. No I/O. */
export const offline = (operation, input) => openEnvelope(respond(envelope(operation, input)));

/** The functions of the native module. */
export function native() {
  if (host === null) {
    throw localError("unsupported", "bigip.call.no-native",
      "the front door needs Node.js and the native module: import bigip-control or bigip-control/sync");
  }
  return host.native();
}

/** Gives the value of [error, value], or throws the error of its class. `failure` is of `programFailed`. */
export function unwrap(result, failure, finish) {
  const [error, value] = result;
  if (error !== null) throw makeError(error, undefined, failure);
  return finish ? finish(value, failure) : value;
}

/** For the number of each call that runs: the last failure of a function of the program that served it, or null. */
const failures = new Map();

/** Keeps `{ code, error }`: what a function of the program threw, and the code that the library gives that failure. */
export function programFailed(call, code, error) {
  if (failures.has(call)) failures.set(call, { code, error });
}

/** Ends the record of a call, and gives its failure or null. */
function endOf(id) {
  const failure = failures.get(id);
  failures.delete(id);
  return failure;
}

/**
 * The wait of an async call, with its own call of the library. An abort cancels the call and rejects with
 * `signal.reason` at once. Before the admission the request ends: nothing is sent, and there is no run. After it, only
 * the wait ends, and the run continues. The native module frees the call after the library returns.
 */
function waited(start, signal, finish) {
  if (signal?.aborted) return Promise.reject(signal.reason);
  let call, id, settled;
  try {
    call = native().callNew(0);
    id = native().callId(call);
    failures.set(id, null);
    settled = Promise.resolve(start(false, call)).then(result => unwrap(result, endOf(id), finish));
  } catch (error) {
    failures.delete(id);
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
    throw rangeError("timeout is a number of milliseconds from 0");
  }
  return timeout;
}

/**
 * One call with I/O. `start(sync, call)` gives it to the native module, with a call of the library or null. The async
 * form gives a Promise and takes `{ signal }`. The sync form waits, and takes `{ timeout }` in milliseconds: the limit
 * of its call, which counts from now. `names` are the other options of the call. `finish(value, failure)` reads the value.
 */
export function io(sync, options, start, names = [], finish = undefined) {
  if (!sync) {
    try {
      return waited(start, optionsOf(options, [...names, "signal"]).signal, finish);
    } catch (error) {
      return Promise.reject(error);
    }
  }
  const timeout = limit(optionsOf(options, [...names, "timeout"]).timeout);
  const call = native().callNew(timeout);
  const id = native().callId(call);
  failures.set(id, null);
  try {
    return unwrap(start(true, call), failures.get(id), finish);
  } finally {
    failures.delete(id);
  }
}

/** As `io`, for a call that uses only the journal. The sync form has no limit. */
export function journal(sync, options, start, names = []) {
  if (!sync) return io(sync, options, start, names);
  optionsOf(options, names);
  return unwrap(start(true, null));
}

const isThenable = value => typeof value?.then === "function";

/**
 * Runs the steps of a call in one form. A generator gives each value that can be a Promise with `yield`. The async form
 * waits for each one, and the sync form refuses a Promise.
 */
export function steps(sync, generator) {
  if (!sync) return stepsAsync(generator);
  let step = generator.next();
  while (!step.done) {
    if (isThenable(step.value)) {
      Promise.resolve(step.value).catch(() => {});
      step = generator.throw(asyncInSync("function"));
    } else {
      step = generator.next(step.value);
    }
  }
  return step.value;
}

async function stepsAsync(generator) {
  let step = generator.next();
  while (!step.done) {
    let value;
    try {
      value = await step.value;
    } catch (error) {
      step = generator.throw(error);
      continue;
    }
    step = generator.next(value);
  }
  return step.value;
}

export function path(value) {
  const list = typeof value === "string" ? [value] : [...value];
  if (!list.every(part => typeof part === "string")) throw argumentError("a path is a string or an array of strings");
  return list;
}

export function isAsyncFunction(value) {
  return typeof value === "function" && (value.constructor?.name === "AsyncFunction"
    || value.constructor?.name === "AsyncGeneratorFunction");
}

export function asyncInSync(what) {
  return localError("unsupported", "bigip.call.async-in-sync",
    `the sync entry needs a sync ${what}: an async ${what} needs the event loop, which a sync call holds`);
}

/** Symbol.asyncDispose and Symbol.dispose, also on a Node.js that does not define them. */
export const asyncDispose = Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose");
export const dispose = Symbol.dispose ?? Symbol.for("nodejs.dispose");

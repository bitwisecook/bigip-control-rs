// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// One call of the library: the host that gives the native module, and the async and the sync form of a call with
// I/O. The package exports the classes of the adaptor through adaptor/index.mjs (Promises) and sync/index.mjs (sync
// results, for Node scripts). The two forms have the same classes: `#sync` selects the form. These modules have no
// import of Node, so that the browser can load them.

import { bindingError, makeError } from "./errors.mjs";

/** The host of Node.js, or null. */
export let host = null;

/** Node.js gives the native module and the functions that call the program. adaptor/native.mjs calls this. */
export function bindHost(value) { host ??= value; }

/** The functions of the native module. */
export function native() {
  if (host === null) {
    throw bindingError("unsupported", "bigip.call.no-native",
      "the front door needs Node.js and the native module: import bigip-control or bigip-control/sync");
  }
  return host.native();
}

/** Gives the value of [error, value], or throws the error of its class. */
export function unwrap(result) {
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
export function io(sync, options, start) {
  if (!sync) return waited(start, options?.signal);
  const timeout = limit(options?.timeout);
  return unwrap(start(true, timeout > 0 ? native().callNew(timeout) : null));
}

export function path(value) {
  const list = typeof value === "string" ? [value] : [...value];
  if (!list.every(part => typeof part === "string")) throw new TypeError("a path is a string or an array of strings");
  return list;
}

export function isAsyncFunction(value) {
  return typeof value === "function" && (value.constructor?.name === "AsyncFunction"
    || value.constructor?.name === "AsyncGeneratorFunction");
}

export function asyncInSync(what) {
  return bindingError("unsupported", "bigip.call.async-in-sync",
    `the sync entry needs a sync ${what}: an async ${what} needs the event loop, which a sync call holds`);
}

/** Symbol.asyncDispose and Symbol.dispose, also on a Node.js that does not define them. */
export const asyncDispose = Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose");
export const dispose = Symbol.dispose ?? Symbol.for("nodejs.dispose");

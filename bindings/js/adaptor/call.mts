// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// One call of the library: the host that gives the native module, and the async and the sync form of a call with
// I/O. `wait` is the form of the main entry, and `block` is the form of the sync entry. These modules have no import
// of Node, so that the browser can load them.

import type { FixtureAnswer } from "./fixture.mjs";
import type { SyncOptions, WaitOptions } from "./run.mjs";
import type { CallHandle, FixtureHandle, HostFunction, Native, Result, Started } from "./host.mjs";
import type { CredentialsFunction } from "./drivers.mjs";
import type { UCSStaging } from "./ucs-download.mjs";
import type { RestRequest, RestSender } from "../transport/index.mjs";
import type { SecretResolverFunction } from "../secret/index.mjs";
import { argumentError, localError, makeError, rangeError } from "./errors.mjs";
import type { ProgramFailure } from "./errors.mjs";
import { optionsOf } from "../internal.mjs";

/** What Node.js gives to these modules. */
export interface Host {
  native(): Native;
  bindCallback<Args extends unknown[]>(callback: (...args: Args) => void): (...args: Args) => void;
  exchange(send: RestSender, sync: boolean): HostFunction;
  resolver(resolve: SecretResolverFunction, sync: boolean): HostFunction;
  credentials(password: CredentialsFunction, sync: boolean): HostFunction;
  staging(destination: UCSStaging, sync: boolean): HostFunction;
  fixtureSend(fixture: FixtureHandle, request: RestRequest): FixtureAnswer;
}

let bound: Host | null = null;

/** Node.js gives the native module and the functions that call the program. adaptor/native.mts calls this. */
export function bindHost(value: Host): void { bound ??= value; }

export function host(): Host {
  if (bound === null) {
    throw localError("unsupported", "bigip.call.no-native",
      "the front door needs Node.js and the native module: import bigip-control or bigip-control/sync");
  }
  return bound;
}

/** The functions of the native module. */
export const native = (): Native => host().native();

/** The `invoke` export of the WebAssembly module, or null. */
let webAssembly: ((request: string) => string) | null = null;

/** The browser package gives the WebAssembly module. */
export function bindWebAssembly(invoke: (request: string) => string): void { webAssembly = invoke; }

/** One request of the binding protocol, as JSON. */
export function envelope(operation: string, input: unknown): string {
  return JSON.stringify({ version: 1, operation, input });
}

/**
 * The result of a reply of the binding protocol, or the error of its class. `failure` is of `programFailed`.
 * `delivery` is for an error that does not say how far the request came. The caller names the type of the result: the
 * library and this package are of one release.
 */
export function openEnvelope<T>(reply: string, failure?: ProgramFailure | null, delivery = "not-sent"): T {
  const { version, result, error } = JSON.parse(reply);
  if (version !== 1 || (result === undefined) === (error === undefined)) {
    throw makeError({
      class: "internal", code: "bigip.protocol.internal", message: "the reply of the library is not valid",
      delivery: "maybe-delivered",
    });
  }
  if (error) {
    throw makeError({ record: { ...error, delivery: error.delivery ?? delivery } },
      failure ? { cause: failure.error } : undefined);
  }
  return result;
}

/** The reply to one request that needs no device, both as the JSON text of the binding protocol. No I/O. */
export const respond = (request: string): string =>
  (webAssembly === null ? unwrap(native().invoke(request)) : webAssembly(request));

/** Runs one operation that needs no device, in this process, and gives its result. No I/O. */
export const offline = <T,>(operation: string, input: unknown): T => openEnvelope<T>(respond(envelope(operation, input)));

/** Gives the value of [error, value], or throws the error of its class. `failure` is of `programFailed`. */
export function unwrap<T>([error, value]: Result<T>, failure?: ProgramFailure | null): T {
  if (error !== null) throw makeError(error, undefined, failure);
  return value;
}

/** For the number of each call that runs: the last failure of a function of the program that served it, or null. */
const failures = new Map<number, ProgramFailure | null>();

/** Keeps what a function of the program threw, and the code that the library gives that failure. */
export function programFailed(call: number, code: string, error: unknown): void {
  if (failures.has(call)) failures.set(call, { code, error });
}

/** Ends the record of a call, and gives its failure or null. */
function endOf(id: number): ProgramFailure | null {
  const failure = failures.get(id) ?? null;
  failures.delete(id);
  return failure;
}

/** Gives a call to the native module, with a call of the library or null. */
export type Start<T> = (sync: boolean, call: CallHandle | null) => Started<T>;

/** Reads the value of a call. */
export type Finish<T, R> = (value: T, failure: ProgramFailure | null) => R;

/**
 * One call with I/O, for the main entry. An abort cancels the call and rejects with `signal.reason` at once. Before the
 * admission the request ends: nothing is sent, and there is no run. After it, only the wait ends, and the run
 * continues. The native module frees the call after the library returns.
 */
export async function wait<T, R>(
  options: WaitOptions | null | undefined, start: Start<T>, finish: Finish<T, R>, names: readonly string[] = [],
  abortMode: "immediate" | "join" = "immediate",
): Promise<R> {
  const { signal } = optionsOf(options, [...names, "signal"]);
  if (signal?.aborted) throw signal.reason;
  const call = native().callNew(0);
  const id = native().callId(call);
  failures.set(id, null);
  const settled = (async () => {
    let result: Result<T>;
    try {
      result = await start(false, call);
    } catch (error) {
      endOf(id);
      throw error;
    }
    const failure = endOf(id);
    return finish(unwrap(result, failure), failure);
  })();
  if (!signal) return settled;
  return new Promise<R>((resolve, reject) => {
    const abort = (): void => {
      native().callCancel(call);
      if (abortMode === "immediate") reject(signal.reason);
    };
    signal.addEventListener("abort", abort, { once: true });
    if (signal.aborted) abort();
    settled.then(value => {
      if (signal.aborted) reject(signal.reason);
      else resolve(value);
    }, error => reject(signal.aborted ? signal.reason : error))
      .finally(() => signal.removeEventListener("abort", abort));
  });
}

function limit(timeout: number | undefined): number {
  if (timeout === undefined || timeout === null) return 0;
  if (typeof timeout !== "number" || !(timeout >= 0) || timeout > 0xffffffff) {
    throw rangeError("timeout is a number of milliseconds from 0");
  }
  return timeout;
}

/** One call with I/O, for the sync entry. The limit of the call counts from now. */
export function block<T, R>(
  options: SyncOptions | null | undefined, start: Start<T>, finish: Finish<T, R>, names: readonly string[] = [],
): R {
  const timeout = limit(optionsOf(options, [...names, "timeout"]).timeout);
  const call = native().callNew(timeout);
  const id = native().callId(call);
  failures.set(id, null);
  try {
    const result = start(true, call) as Result<T>;
    const failure = failures.get(id) ?? null;
    return finish(unwrap(result, failure), failure);
  } finally {
    failures.delete(id);
  }
}

/** As `block`, for a call that uses only the journal. It has no limit. */
export function blockJournal<T, R>(
  options: object | null | undefined, start: Start<T>, finish: (value: T) => R, names: readonly string[] = [],
): R {
  optionsOf(options, names);
  return finish(unwrap(start(true, null) as Result<T>));
}

/** For a call that gives nothing. */
export const nothing = (): void => {};

export const isThenable = (value: unknown): value is PromiseLike<unknown> =>
  value !== null && (typeof value === "object" || typeof value === "function")
  && typeof (value as { then?: unknown }).then === "function";

/** The steps of a call. It gives each value that can be a Promise with `yield`, and gets the value back. */
export type Steps<R> = Generator<unknown, R, any>;

/** Runs the steps of a call for the main entry, and waits for each Promise. */
export async function waitSteps<R>(generator: Steps<R>): Promise<R> {
  let step = generator.next();
  while (!step.done) {
    let value: unknown;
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

/** Runs the steps of a call for the sync entry, and refuses a Promise. */
export function blockSteps<R>(generator: Steps<R>): R {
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

export function path(value: string | readonly string[]): readonly string[] {
  const list = typeof value === "string" ? [value] : [...value];
  if (!list.every(part => typeof part === "string")) throw argumentError("a path is a string or an array of strings");
  return list;
}

export function isAsyncFunction(value: unknown): boolean {
  return typeof value === "function" && (value.constructor?.name === "AsyncFunction"
    || value.constructor?.name === "AsyncGeneratorFunction");
}

export function asyncInSync(what: string): Error {
  return localError("unsupported", "bigip.call.async-in-sync",
    `the sync entry needs a sync ${what}: an async ${what} needs the event loop, which a sync call holds`);
}

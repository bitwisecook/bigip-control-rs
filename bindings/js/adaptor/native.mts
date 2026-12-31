// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The Node.js host of the front door: the native module, and the functions that give each call of the library to an
// exchange, a resolver or a credentials function of the program. The package does not export this module.

import { AsyncResource } from "node:async_hooks";
import { createRequire } from "node:module";
import { SecretValue } from "../secret/secret.mjs";
import type { SecretLookup, SecretResolverFunction } from "../secret/secret.mjs";
import { requestOf } from "../transport/exchange.mjs";
import type { ExchangeAnswer, RestAnswer, RestRequest, RestSender } from "../transport/exchange.mjs";
import { asyncInSync, bindHost, isThenable, programFailed } from "./call.mjs";
import type { CredentialsFunction } from "./drivers.mjs";
import type { UCSStaging } from "./ucs-download.mjs";
import { argumentError, makeError } from "./errors.mjs";
import type { FixtureAnswer } from "./fixture.mjs";
import type { FixtureHandle, HostFunction, Native, SlotHandle } from "./host.mjs";
import { checkRuntime } from "./runtime.mjs";

// The version of the ABI in bindings/c/bigip/call.h.
const ABI_VERSION = 2;

let loaded: Native | null = null;

function load(): Native {
  if (loaded !== null) return loaded;
  checkRuntime();
  const platform = `${process.platform}-${process.arch}`;
  let native: { readonly abiVersion?: number; readonly adaptor: Native };
  try {
    native = createRequire(import.meta.url)(`../../native/${platform}/bigip.node`);
  } catch (cause) {
    throw makeError({
      code: "bigip.call.no-native",
      class: "unsupported",
      message: `the front door needs the native module of bigip-control for ${platform}: see docs/build-bindings.md`,
    }, { cause });
  }
  if (native.abiVersion !== ABI_VERSION) {
    throw makeError({
      code: "bigip.abi.version",
      class: "unsupported",
      message: `the native module of bigip-control for ${platform} has version ${native.abiVersion ?? "none"} of the `
        + `ABI, and the package needs version ${ABI_VERSION}: install both from the same release`,
    });
  }
  return loaded = native.adaptor;
}

const slots = new WeakMap<RestRequest, SlotHandle>();
const answered: FixtureAnswer = Object.freeze({ answered: true });

function headerList(headers: NonNullable<RestAnswer["headers"]> | Headers): readonly string[] {
  const entries = Symbol.iterator in headers && typeof headers[Symbol.iterator] === "function"
    ? [...headers as Iterable<readonly [string, string]>] : Object.entries(headers);
  const list = entries.flatMap(([name, values]) =>
    [values].flat().filter(value => value !== undefined).flatMap(value => [String(name), String(value)]));
  if (!list.every(text => /^[\t\x20-\x7e\x80-\xff]*$/.test(text))) throw argumentError("a header is not correct");
  return list;
}

function bodyOf(body: unknown): Uint8Array {
  if (body instanceof Uint8Array) return body;
  if (body instanceof ArrayBuffer) return new Uint8Array(body);
  if (body == null || typeof body === "string") return new TextEncoder().encode(body ?? "");
  throw argumentError("the body must be text, a Uint8Array or an ArrayBuffer");
}

/** Gives one answer to the library. A `Response` of `fetch` needs the async form. */
function give(slot: SlotHandle, answer: ExchangeAnswer, sync: boolean): void | Promise<void> {
  const adaptor = load();
  if (answer === answered) {
    adaptor.slotAnswer(slot);
    return undefined;
  }
  if (answer === null || typeof answer !== "object" || !("status" in answer) || typeof answer.status !== "number") {
    throw argumentError("the exchange gave no answer with a status");
  }
  const headers = headerList(answer.headers ?? {});
  const deliver = (body: Uint8Array): void => {
    if (!adaptor.slotAnswer(slot, answer.status, headers, body)) {
      throw argumentError("the answer of the exchange is not a correct HTTP response");
    }
  };
  if ("arrayBuffer" in answer && typeof answer.arrayBuffer === "function") {
    if (sync) throw argumentError("the sync entry needs a body that is text or bytes");
    return answer.arrayBuffer().then(bytes => deliver(new Uint8Array(bytes)));
  }
  return deliver(bodyOf(answer.body));
}

/**
 * The function that the native module calls for each request to an exchange of the program. The exchange sees the
 * AsyncLocalStorage of the call that made it.
 */
function exchange(send: RestSender, sync: boolean): HostFunction {
  return AsyncResource.bind((
    slot: SlotHandle, method: string, target: string, headers: readonly (readonly [string, string])[],
    body: RestRequest["body"],
  ): void => {
    const adaptor = load();
    const request = requestOf(method, target, Object.freeze(Object.fromEntries(headers)), body);
    slots.set(request, slot);
    const done = (): void => { body?.fill(0); };
    const fail = (error: unknown): void => {
      done();
      programFailed(adaptor.slotFail(slot), "bigip.driver.failed", error);
    };
    try {
      const answer = send(request);
      if (isThenable(answer)) {
        if (sync) {
          Promise.resolve(answer).catch(() => {});
          fail(argumentError("the sync entry needs a sync exchange"));
        } else {
          Promise.resolve(answer).then(value => give(slot, value, false)).then(done, fail);
        }
        return;
      }
      const given = give(slot, answer as ExchangeAnswer, sync);
      if (isThenable(given)) given.then(done, fail);
      else done();
    } catch (error) {
      fail(error);
    }
  });
}

function secretBytes(found: unknown): Uint8Array | null {
  if (found === null || found === undefined) return null;
  if (found instanceof SecretValue) return found.revealBytes();
  if (found instanceof Uint8Array) return found;
  if (typeof found === "string") return new TextEncoder().encode(found);
  throw argumentError("a resolver gives text, a Uint8Array, a SecretValue, or null");
}

/** Asks a function of the program for a secret, and gives it to the library. */
function ask(slot: SlotHandle, sync: boolean, what: string, code: string, nullFails: boolean, find: () => unknown): void {
  const adaptor = load();
  const fail = (error: unknown): void => programFailed(adaptor.slotFail(slot), code, error);
  const answer = (found: unknown): void => {
    const bytes = secretBytes(found);
    if (bytes === null && nullFails) {
      adaptor.slotFail(slot);
      return;
    }
    try {
      adaptor.slotSecret(slot, bytes);
    } finally {
      if (found instanceof SecretValue) found.clear();
      else bytes?.fill(0);
    }
  };
  try {
    const found = find();
    if (!isThenable(found)) {
      answer(found);
    } else if (sync) {
      Promise.resolve(found).catch(() => {});
      fail(asyncInSync(what));
    } else {
      Promise.resolve(found).then(answer).catch(fail);
    }
  } catch (error) {
    fail(error);
  }
}

/** The function that the native module calls for each secret that a driver needs. */
const resolver = (resolve: SecretResolverFunction, sync: boolean): HostFunction =>
  AsyncResource.bind((slot: SlotHandle, lookup: SecretLookup) =>
    ask(slot, sync, "resolver", "bigip.secret.resolver-failed", false,
      () => resolve(Object.freeze({ ...lookup, settings: Object.freeze(lookup.settings) }))));

/**
 * The function that the native module calls at each login for the password of an account. Null, a failure or an
 * async answer in the sync entry fails the login.
 */
const credentials = (password: CredentialsFunction, sync: boolean): HostFunction =>
  AsyncResource.bind((slot: SlotHandle, authority: string, account: string) =>
    ask(slot, sync, "credentials function", "bigip.credentials.failed", true, () => password(authority, account)));

function fixtureSend(fixture: FixtureHandle, request: RestRequest): FixtureAnswer {
  const slot = slots.get(request);
  if (slot === undefined) throw argumentError("the fixture answers only a request that the library gave");
  if (!load().fixtureAnswer(fixture, slot)) throw new Error("the fixture did not answer the request");
  return answered;
}

/** Completes each borrowed write before the next range can be fetched. */
function staging(destination: UCSStaging, sync: boolean): HostFunction {
  return AsyncResource.bind((slot: SlotHandle, bytes: Uint8Array | null): void => {
    const adaptor = load();
    const fail = (error: unknown): void => programFailed(adaptor.slotFail(slot), "bigip.file.sink", error);
    const done = (result: unknown): void => {
      if (result !== undefined) throw argumentError("UCS staging must accept the whole part or throw");
      adaptor.slotStaged(slot);
    };
    try {
      const result = bytes === null ? destination.flush() : destination.write(bytes);
      if (isThenable(result)) {
        if (sync) {
          Promise.resolve(result).catch(() => {});
          fail(argumentError("the sync entry needs a synchronous UCS staging writer"));
        } else {
          Promise.resolve(result).then(done).catch(fail);
        }
      } else {
        done(result);
      }
    } catch (error) {
      fail(error);
    }
  });
}

bindHost({ native: load, bindCallback: callback => AsyncResource.bind(callback),
  exchange, resolver, credentials, fixtureSend, staging });

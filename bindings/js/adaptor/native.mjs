// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The Node.js host of the front door: the native module, and the functions that give each call of the library to an
// exchange, a resolver or a credentials function of the program. The package does not export this module.

import { AsyncResource } from "node:async_hooks";
import { createRequire } from "node:module";
import { RestRequest } from "../transport/index.mjs";
import { SecretValue } from "../secret/secret.mjs";
import { asyncInSync, bindHost, programFailed } from "./call.mjs";
import { makeError } from "./errors.mjs";
import { checkRuntime } from "./runtime.mjs";

// The version of the ABI in bindings/c/bigip/call.h.
const ABI_VERSION = 1;

let module = null;

function load() {
  if (module === null) {
    checkRuntime();
    const platform = `${process.platform}-${process.arch}`;
    let native;
    try {
      native = createRequire(import.meta.url)(`../native/${platform}/bigip.node`);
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
    module = native.adaptor;
  }
  return module;
}

const slots = new WeakMap();
const answered = Object.freeze({ answered: true });

const isThenable = value => value !== null && (typeof value === "object" || typeof value === "function")
  && typeof value.then === "function";

function headerList(headers) {
  const entries = typeof headers[Symbol.iterator] === "function" ? [...headers] : Object.entries(headers);
  const list = entries.flatMap(([name, values]) =>
    [values].flat().filter(value => value !== undefined).flatMap(value => [String(name), String(value)]));
  if (!list.every(text => /^[\t\x20-\x7e\x80-\xff]*$/.test(text))) throw new TypeError("a header is not correct");
  return list;
}

function bodyOf(body) {
  if (body instanceof Uint8Array) return body;
  if (body instanceof ArrayBuffer) return new Uint8Array(body);
  if (body == null || typeof body === "string") return new TextEncoder().encode(body ?? "");
  throw new TypeError("the body must be text, a Uint8Array or an ArrayBuffer");
}

/** Gives one answer to the library. A `Response` of `fetch` needs the async form. */
function give(slot, answer, sync) {
  const adaptor = load();
  if (answer === answered) return adaptor.slotAnswer(slot);
  if (answer === null || typeof answer !== "object" || typeof answer.status !== "number") {
    throw new TypeError("the exchange gave no answer with a status");
  }
  const headers = headerList(answer.headers ?? {});
  const deliver = body => {
    if (!adaptor.slotAnswer(slot, answer.status, headers, body)) {
      throw new TypeError("the answer of the exchange is not a correct HTTP response");
    }
  };
  if (typeof answer.arrayBuffer === "function" && !(answer.body instanceof Uint8Array)) {
    if (sync) throw new TypeError("the sync entry needs a body that is text or bytes");
    return answer.arrayBuffer().then(bytes => deliver(new Uint8Array(bytes)));
  }
  return deliver(bodyOf(answer.body));
}

/**
 * The function that the native module calls for each request to an exchange of the program. The exchange sees the
 * AsyncLocalStorage of the call that made it. `failed` gets the error of the exchange.
 */
function exchange(send, sync, failed) {
  return AsyncResource.bind((slot, method, target, headers, body) => {
    const adaptor = load();
    const request = new RestRequest(method, target, Object.freeze(Object.fromEntries(headers)), body);
    slots.set(request, slot);
    const done = () => body?.fill(0);
    const fail = error => {
      done();
      failed?.(error);
      programFailed(adaptor.slotFail(slot), "bigip.driver.failed", error);
    };
    try {
      const answer = send(request);
      if (isThenable(answer)) {
        if (sync) {
          Promise.resolve(answer).catch(() => {});
          return fail(new TypeError("the sync entry needs a sync exchange"));
        }
        Promise.resolve(answer).then(value => give(slot, value, false)).then(done, fail);
        return undefined;
      }
      const given = give(slot, answer, sync);
      if (isThenable(given)) given.then(done, fail);
      else done();
    } catch (error) {
      fail(error);
    }
    return undefined;
  });
}

function secretBytes(found) {
  if (found === null || found === undefined) return null;
  if (found instanceof SecretValue) return found.revealBytes();
  if (found instanceof Uint8Array) return found;
  if (typeof found === "string") return new TextEncoder().encode(found);
  throw new TypeError("a resolver gives text, a Uint8Array, a SecretValue, or null");
}

/** The function that the native module calls for each secret that a driver needs. */
function resolver(resolve, sync) {
  return AsyncResource.bind((slot, lookup) => {
    const adaptor = load();
    const fail = error => programFailed(adaptor.slotFail(slot), "bigip.secret.resolver-failed", error);
    const answer = found => {
      const bytes = secretBytes(found);
      try {
        adaptor.slotSecret(slot, bytes);
      } finally {
        if (found instanceof SecretValue) found.clear();
        else bytes?.fill(0);
      }
    };
    try {
      const found = resolve(Object.freeze({ ...lookup, settings: Object.freeze(lookup.settings) }));
      if (isThenable(found)) {
        if (sync) {
          Promise.resolve(found).catch(() => {});
          fail(asyncInSync("resolver"));
          return;
        }
        Promise.resolve(found).then(answer).catch(fail);
        return;
      }
      answer(found);
    } catch (error) {
      fail(error);
    }
  });
}

/**
 * The function that the native module calls at each login for the password of an account. Null, a failure or an
 * async answer in the sync entry fails the login.
 */
function credentials(password, sync) {
  return AsyncResource.bind((slot, authority, account) => {
    const adaptor = load();
    const fail = error => programFailed(adaptor.slotFail(slot), "bigip.credentials.failed", error);
    const answer = found => {
      if (found === null || found === undefined) {
        adaptor.slotFail(slot);
        return;
      }
      const bytes = secretBytes(found);
      try {
        adaptor.slotSecret(slot, bytes);
      } finally {
        if (found instanceof SecretValue) found.clear();
        else bytes.fill(0);
      }
    };
    try {
      const found = password(authority, account);
      if (isThenable(found)) {
        if (sync) {
          Promise.resolve(found).catch(() => {});
          fail(asyncInSync("credentials function"));
          return;
        }
        Promise.resolve(found).then(answer).catch(fail);
        return;
      }
      answer(found);
    } catch (error) {
      fail(error);
    }
  });
}

function fixtureSend(fixture, request) {
  const slot = slots.get(request);
  if (slot === undefined) throw new TypeError("the fixture answers only a request that the library gave");
  if (!load().fixtureAnswer(fixture, slot)) throw new Error("the fixture did not answer the request");
  return answered;
}

bindHost({ native: load, exchange, resolver, credentials, fixtureSend });

/** The functions of the native module. model/_kinds.mjs reads the interface of the generated classes with it. */
export { load as nativeAdaptor };

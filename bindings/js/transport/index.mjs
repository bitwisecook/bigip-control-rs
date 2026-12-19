// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { AsyncResource } from "node:async_hooks";
import { createRequire } from "node:module";
import { openEnvelope } from "../errors.mjs";
import { senders } from "../internal.mjs";

export { Connection } from "./connection.mjs";
export { ArchiveDriver, RestDriver, TmshDriver, TmuiDriver } from "./transport.mjs";

/** One iControl REST request for an `Exchange`. `console.log` does not show its body. */
export class RestRequest {
  #body;

  constructor(method, target, headers, body) {
    /**
     * @type {string}
     * @readonly
     */
    this.method = method;
    /**
     * Path and query, without the host.
     * @type {string}
     * @readonly
     */
    this.target = target;
    /**
     * Headers, without credentials.
     * @type {Readonly<Record<string, string>>}
     * @readonly
     */
    this.headers = headers;
    this.#body = body;
    Object.freeze(this);
  }

  /**
   * Body, or null for a read. It can contain the value of a secret, so do not log it. The library overwrites this
   * array after the driver gives its answer.
   * @type {Uint8Array|null}
   */
  get body() { return this.#body; }
}

/**
 * Answer of the device, for each status. A `Response` from `fetch` is also an answer.
 * @typedef {object} RestAnswer
 * @property {number} status HTTP status.
 * @property {Iterable<string[]>|Record<string, (string|string[])>} [headers] Headers. A record can have an
 * array for a header that occurs more than one time, as `headers` of `http.IncomingMessage` does.
 * @property {string|Uint8Array|ArrayBuffer|null} [body] Body.
 */

/**
 * Sends one request. It adds the credentials and sends the request one time. Use a time limit for each request.
 * @callback RestSender
 * @param {RestRequest} request Request.
 * @returns {Response|RestAnswer|Promise<Response|RestAnswer>} Answer.
 */

function headerList(headers) {
  const entries = typeof headers[Symbol.iterator] === "function" ? [...headers] : Object.entries(headers);
  const list = entries.flatMap(([name, values]) =>
    [values].flat().filter(value => value !== undefined).flatMap(value => [String(name), String(value)]));
  // A header contains bytes, and each character is one byte.
  if (!list.every(text => /^[\t\x20-\x7e\x80-\xff]*$/.test(text))) throw new TypeError("a header is not correct");
  return list;
}

async function bodyBytes(answer) {
  if (typeof answer.arrayBuffer === "function") return new Uint8Array(await answer.arrayBuffer());
  const { body } = answer;
  if (body instanceof Uint8Array) return body;
  if (body instanceof ArrayBuffer) return new Uint8Array(body);
  if (body == null || typeof body === "string") return new TextEncoder().encode(body ?? "");
  throw new TypeError("the body must be text, a Uint8Array or an ArrayBuffer");
}

/** Gives the status, the headers and the body to the native module. */
async function exchange(send, method, target, headers, body) {
  try {
    const answer = await send(new RestRequest(method, target, Object.freeze(Object.fromEntries(headers)), body));
    return [answer.status, headerList(answer.headers ?? {}), await bodyBytes(answer)];
  } finally {
    body?.fill(0);
  }
}

function loadNative() {
  const platform = `${process.platform}-${process.arch}`;
  try {
    return createRequire(import.meta.url)(`../native/${platform}/bigip.node`);
  } catch (cause) {
    throw new Error(`an Exchange needs the native module of bigip-control for ${platform}. `
      + "See docs/build-bindings.md", { cause });
  }
}

/**
 * An exchange that you write, with your own HTTP client: it sends one request and gives the answer. The library makes
 * each `RestRequest`, and decodes and checks each answer. The library operates in this process, and not in a bridge
 * process.
 *
 * `Connection.exchange(exchange)` takes it, for `Adaptor.open`. The older `createClient().adaptor({ driver })` also
 * takes it: each read of that adaptor gives a Promise, because your function can be `async`. If your function fails,
 * the result is not known. Its error is `cause` of the `BindingError` or the `SecretError`, and its text is not in
 * their message.
 *
 * Give `verifiesTls: true` if your function verifies the certificate of the appliance. The library sends a secret only
 * through an exchange that does, because another host could read it.
 *
 * An `Estate` and `Adaptor.applyDeclared` need a driver of the library.
 * @example
 * const exchange = new Exchange(({ method, target, headers, body }) => fetch(new URL(target, origin), {
 *   method, body, headers: { ...headers, authorization }, redirect: "manual", signal: AbortSignal.timeout(30_000),
 * }), { verifiesTls: true });
 * const adaptor = await Adaptor.open({ east: new RestDriver(Connection.exchange(exchange)) });
 */
export class Exchange {
  #native = loadNative();
  #secrets;
  #send;
  #verifiesTls;

  /**
   * @param {RestSender} send Function that sends one request.
   * @param {object} [options] Settings.
   * @param {SecretSource|null} [options.secrets] Resolver for `Adaptor.writeSecret`.
   * @param {boolean} [options.verifiesTls] True if `send` verifies the certificate of the appliance.
   * @throws {Error} If the package has no native module for this platform.
   */
  constructor(send, { secrets = null, verifiesTls = false } = {}) {
    if (typeof send !== "function") throw new TypeError("expected a function that sends a request");
    this.#send = send;
    senders.set(this, send);
    this.#secrets = secrets;
    this.#verifiesTls = verifiesTls === true;
  }

  /**
   * True if the function verifies the certificate of the appliance. Only then does the library send a secret through it.
   * @type {boolean}
   */
  get verifiesTls() { return this.#verifiesTls; }

  /**
   * Resolver that gets the value of a token. `console.log` does not show it.
   * @type {SecretSource|null}
   */
  get secrets() { return this.#secrets; }

  async _invoke(operation, input) {
    let cause;
    const request = JSON.stringify({ version: 1, operation, input });
    // The exchange sees the AsyncLocalStorage of the read.
    const reply = await this.#native.invoke(request, AsyncResource.bind((method, target, headers, body, end) => {
      exchange(this.#send, method, target, headers, body).then(answer => end(...answer)).catch(error => {
        cause = error;
        end();
      });
    }), this.#verifiesTls);
    return openEnvelope(reply, cause);
  }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { optionsOf, senders } from "../internal.mjs";
import { argumentError } from "../adaptor/errors.mjs";

export { Connection } from "./connection.mjs";
export { ArchiveDriver, RestDriver, TmctlDriver, TmshDriver, TmuiDriver } from "./transport.mjs";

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

/**
 * An exchange that you write, with your own HTTP client: it sends one request and gives the answer. The library makes
 * each `RestRequest`, and decodes and checks each answer, in this process.
 *
 * `Connection.exchange(exchange)` takes it. If your function fails, the result is not known. Its
 * error is the `cause` of the error of the call, and its text is not in the message.
 *
 * Give `verifiesTls: true` if your function verifies the certificate of the appliance. The library sends a secret only
 * through an exchange that does, because another host could read it.
 * @example
 * const exchange = new Exchange(({ method, target, headers, body }) => fetch(new URL(target, origin), {
 *   method, body, headers: { ...headers, authorization }, redirect: "manual", signal: AbortSignal.timeout(30_000),
 * }), { verifiesTls: true });
 * const adaptor = await Adaptor.open({ east: new RestDriver(Connection.exchange(exchange)) });
 */
export class Exchange {
  #verifiesTls;

  /**
   * @param {RestSender} send Function that sends one request.
   * @param {object} [options] Settings.
   * @param {boolean} [options.verifiesTls] True if `send` verifies the certificate of the appliance.
   */
  constructor(send, options) {
    const { verifiesTls = false } = optionsOf(options, ["verifiesTls"]);
    if (typeof send !== "function") throw argumentError("expected a function that sends a request");
    senders.set(this, send);
    this.#verifiesTls = verifiesTls === true;
  }

  /**
   * True if the function verifies the certificate of the appliance. Only then does the library send a secret through it.
   * @type {boolean}
   */
  get verifiesTls() { return this.#verifiesTls; }
}

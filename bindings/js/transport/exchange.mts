// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The exchange: one HTTP request and its answer, through a function of the program.

import type { FixtureAnswer } from "../adaptor/fixture.mjs";
import { argumentError } from "../adaptor/errors.mjs";
import { made, onlyLibrary, optionsOf } from "../internal.mjs";

export let requestOf: (
  method: string, target: string, headers: Readonly<Record<string, string>>, body: Uint8Array<ArrayBuffer> | null,
) => RestRequest;

/** One iControl REST request for an `Exchange`. `console.log` does not show its body. */
export class RestRequest {
  readonly #body: Uint8Array<ArrayBuffer> | null;
  readonly method: string;
  /** Path and query, without the host. */
  readonly target: string;
  /** Headers, without credentials. */
  readonly headers: Readonly<Record<string, string>>;

  static { requestOf = (...parts) => new RestRequest(made, ...parts); }

  private constructor(
    token: typeof made, method: string, target: string, headers: Readonly<Record<string, string>>,
    body: Uint8Array<ArrayBuffer> | null,
  ) {
    onlyLibrary(token, "the library makes each RestRequest");
    this.method = method;
    this.target = target;
    this.headers = headers;
    this.#body = body;
    Object.freeze(this);
  }

  /**
   * Body, or null for a read. It can contain the value of a secret, so do not log it. The library overwrites this
   * array after the driver gives its answer.
   */
  get body(): Uint8Array<ArrayBuffer> | null { return this.#body; }
}

/** Answer of the device, for each status. A `Response` from `fetch` is also an answer. */
export interface RestAnswer {
  readonly status: number;
  /**
   * A record can have an array for a header that occurs more than one time, as `headers` of `http.IncomingMessage`
   * does.
   */
  readonly headers?: Iterable<readonly [string, string]> | Readonly<Record<string, string | readonly string[] | undefined>>;
  readonly body?: string | Uint8Array | ArrayBuffer | null;
}

/** What an exchange of the main entry gives. A sync or an async function is correct. */
export type ExchangeAnswer = Response | RestAnswer | FixtureAnswer;

/** Sends one request. It adds the credentials and sends the request one time. Use a time limit for each request. */
export type RestSender = (request: RestRequest) => ExchangeAnswer | PromiseLike<ExchangeAnswer>;

/** An exchange of the main entry: an object with `send(request)`. `send` can return a Promise. */
export interface ExchangeLike {
  send(request: RestRequest): ExchangeAnswer | PromiseLike<ExchangeAnswer>;
  /** True if `send` verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls?: boolean;
}

/**
 * An exchange that you write, with your own HTTP client: it sends one request and gives the answer. The library makes
 * each `RestRequest`, and decodes and checks each answer, in this process.
 *
 * `Connection.exchange(exchange)` takes it. If your function fails, the result is not known. Its error is
 * the `cause` of the error of the call, and its text is not in the message.
 *
 * @example
 * ```ts
 * const exchange = new Exchange(({ method, target, headers, body }) => fetch(new URL(target, origin), {
 *   method, body, headers: { ...headers, authorization }, redirect: "manual", signal: AbortSignal.timeout(30_000),
 * }), { verifiesTls: true });
 * await using adaptor = await Adaptor.open({ east: new RestDriver(Connection.exchange(exchange)) });
 * ```
 */
export class Exchange implements ExchangeLike {
  readonly #send: RestSender;
  readonly #verifiesTls: boolean;

  /**
   * @param send Function that sends one request.
   * @param options Give `verifiesTls: true` if `send` verifies the certificate of the appliance. The library sends a
   * secret only through an exchange that does, because another host could read it.
   */
  constructor(send: RestSender, options?: { verifiesTls?: boolean | undefined }) {
    const { verifiesTls = false } = optionsOf(options, ["verifiesTls"]);
    if (typeof send !== "function") throw argumentError("expected a function that sends a request");
    this.#send = send;
    this.#verifiesTls = verifiesTls === true;
  }

  /** True if the function verifies the certificate of the appliance. Only then does the library send a secret through it. */
  get verifiesTls(): boolean { return this.#verifiesTls; }

  /** Sends one request with the function. */
  send(request: RestRequest): ExchangeAnswer | PromiseLike<ExchangeAnswer> { return this.#send(request); }

  /** @internal */
  static sender(exchange: ExchangeLike): RestSender {
    return #send in exchange ? exchange.#send : exchange.send.bind(exchange);
  }
}

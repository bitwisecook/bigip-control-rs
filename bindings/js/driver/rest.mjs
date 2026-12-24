// SPDX-License-Identifier: MIT

// The iControl REST driver. The package exports it through driver/index.mjs.

import { offline } from "../adaptor/call.mjs";
import { overDriver } from "../adaptor/drivers.mjs";
import { then } from "../internal.mjs";
import { argumentError } from "../adaptor/errors.mjs";

function restBinding(template, parameters, query) {
  const entries = query instanceof URLSearchParams ? [...query.entries()] : Object.entries(query);
  if (new Set(entries.map(([name]) => name)).size !== entries.length) {
    throw argumentError("route queries accept one value per name");
  }
  return {
    route: template, parameters,
    query: Object.fromEntries(entries.map(([name, value]) => [name, String(value)])),
  };
}

/**
 * Read-only catalogue route with its path parameters, on the connection of a driver. `RestDriver.route` makes it. Each
 * read takes `credentials`, a function that gives the password of the account, and the options of a wait.
 */
export class Route {
  #driver;
  #sync;

  /**
   * Encodes a v21 route template, its path parameters and a query as a request target. No I/O.
   * @param {string} template Route template of the catalogue.
   * @param {string[]} [parameters] Path parameters in the order of the template. Do not escape them.
   * @param {URLSearchParams|object} [query] Query arguments. Each name can occur only once.
   * @returns {string}
   * @throws {BigipError} If the catalogue does not have the route, or a parameter is not correct.
   */
  static requestTarget(template, parameters = [], query = {}) {
    return offline("rest_bind", restBinding(template, parameters, query));
  }

  constructor(driver, template, parameters, sync) {
    this.#driver = driver;
    this.#sync = sync;
    this.template = template;
    this.parameters = Object.freeze([...parameters]);
    Object.freeze(this);
  }

  /** Read the collection or resource. */
  get(query, options) { return this.#inspect("GET", query, options); }
  /** Read the response headers. */
  head(query, options) { return this.#inspect("HEAD", query, options); }
  /** Read the methods that the device advertises for this route. */
  options(query, options) { return this.#inspect("OPTIONS", query, options); }

  /** Encode the request target. No I/O. */
  requestTarget(query) { return Route.requestTarget(this.template, this.parameters, query); }

  #inspect(method, query = {}, options = {}) {
    const input = { method, ...restBinding(this.template, this.parameters, query) };
    return then(overDriver(this.#driver, "rest_inspect", input, options, this.#sync),
      response => new RestResponse(response));
  }
}

/** HTTP response. `headerEntries` keeps repeated headers, and `body` is the byte array of the response. */
export class RestResponse {
  constructor({ status, headers, encoding, body, body_base64 }) {
    this.status = status;
    this.headerEntries = headers;
    this.headers = new Headers(headers);
    this.body = body_base64 !== undefined || encoding === "base64"
      ? Uint8Array.from(atob(body_base64 ?? body), byte => byte.charCodeAt(0))
      : new TextEncoder().encode(encoding === "json" ? JSON.stringify(body) : body);
  }

  text() { return new TextDecoder().decode(this.body); }
  json() { return JSON.parse(this.text()); }
}

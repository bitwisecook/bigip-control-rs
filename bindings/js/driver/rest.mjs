// SPDX-License-Identifier: MIT

// The iControl REST driver. The package exports it through driver/index.mjs.

import { then } from "../internal.mjs";

export function restBinding(template, parameters, query) {
  const entries = query instanceof URLSearchParams ? [...query.entries()] : Object.entries(query);
  if (new Set(entries.map(([name]) => name)).size !== entries.length) {
    throw new TypeError("route queries accept one value per name");
  }
  return {
    route: template, parameters,
    query: Object.fromEntries(entries.map(([name, value]) => [name, String(value)])),
  };
}

/** Read-only catalogue route with its path parameters. */
export class Route {
  constructor(adaptor, template, parameters) {
    this.adaptor = adaptor;
    this.template = template;
    this.parameters = Object.freeze([...parameters]);
  }

  /** Read the collection or resource. */
  get(query) { return this._inspect("GET", query); }
  /** Read the response headers. */
  head(query) { return this._inspect("HEAD", query); }
  /** Read the methods that the device advertises for this route. */
  options(query) { return this._inspect("OPTIONS", query); }

  /** Encode the request target without a connection to the device. */
  requestTarget(query) {
    return this.adaptor.client.restRequestTarget(this.template, this.parameters, query);
  }

  _inspect(method, query = {}) {
    const input = { method, ...restBinding(this.template, this.parameters, query) };
    return then(this.adaptor._request("rest_inspect", input), response => new RestResponse(response));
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

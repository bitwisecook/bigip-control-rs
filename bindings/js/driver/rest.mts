// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A route of iControl REST, and its response.

import { offline } from "../adaptor/call.mjs";
import { waitDriver } from "../adaptor/drivers.mjs";
import { argumentError } from "../adaptor/errors.mjs";
import type { DriverOptions } from "../adaptor/run.mjs";
import { made, onlyLibrary } from "../internal.mjs";
import type { JsonValue } from "../model/index.mjs";
import type { ConnectedDriver } from "../transport/options.mjs";

/** Query arguments. Each name can occur only once. */
export type Query = URLSearchParams | Record<string, string | number | boolean>;

interface Binding {
  readonly route: string;
  readonly parameters: readonly string[];
  readonly query: Readonly<Record<string, string>>;
}

function restBinding(template: string, parameters: readonly string[], query: Query): Binding {
  const entries: [string, unknown][] = query instanceof URLSearchParams ? [...query.entries()] : Object.entries(query);
  if (new Set(entries.map(([name]) => name)).size !== entries.length) {
    throw argumentError("route queries accept one value per name");
  }
  return {
    route: template, parameters,
    query: Object.fromEntries(entries.map(([name, value]) => [name, String(value)])),
  };
}

/** What the routes of the two entries have. */
export abstract class RouteFacts {
  /** Route template of the catalogue. */
  readonly template: string;
  /** Path parameters in the order of the template. */
  readonly parameters: readonly string[];

  /**
   * Encode a v21 route template, its path parameters and a query as a request target. No I/O.
   * @throws `BigipError` if the catalogue does not have the route, or a parameter is not correct.
   */
  static requestTarget(template: string, parameters: readonly string[] = [], query: Query = {}): string {
    return offline("rest_bind", restBinding(template, parameters, query));
  }

  /** @internal */
  protected constructor(token: typeof made, template: string, parameters: readonly string[]) {
    onlyLibrary(token, "use driver.route(template, ...parameters)");
    this.template = template;
    this.parameters = Object.freeze([...parameters]);
  }

  /** Encode the request target. No I/O. */
  requestTarget(query: Query = {}): string { return RouteFacts.requestTarget(this.template, this.parameters, query); }
}

export type Method = "GET" | "HEAD" | "OPTIONS";

/** The input of one read of a route. */
export const inspection = (route: RouteFacts, method: Method, query: Query = {}): Binding & { method: Method } =>
  ({ method, ...restBinding(route.template, route.parameters, query) });

export let routeOf: (driver: ConnectedDriver, template: string, parameters: readonly string[]) => Route;

/**
 * Read-only catalogue route with its path parameters, on the connection of a driver. `RestDriver.route` makes it. The
 * options of each read have `credentials`, a function that gives the password of the account.
 */
export class Route extends RouteFacts {
  readonly #driver: ConnectedDriver;

  static { routeOf = (...parts) => new Route(made, ...parts); }

  private constructor(token: typeof made, driver: ConnectedDriver, template: string, parameters: readonly string[]) {
    super(token, template, parameters);
    this.#driver = driver;
    Object.freeze(this);
  }

  /** Read the collection or resource. */
  async get(query?: Query, options?: DriverOptions): Promise<RestResponse> { return this.#inspect("GET", query, options); }
  /** Read the response headers. */
  async head(query?: Query, options?: DriverOptions): Promise<RestResponse> { return this.#inspect("HEAD", query, options); }
  /** Read the methods that the device advertises for this route. */
  async options(query?: Query, options?: DriverOptions): Promise<RestResponse> {
    return this.#inspect("OPTIONS", query, options);
  }

  async #inspect(method: Method, query?: Query, options?: DriverOptions): Promise<RestResponse> {
    return waitDriver(this.#driver, "rest_inspect", inspection(this, method, query), options, responseOf);
  }
}

interface RawResponse {
  readonly status: number;
  readonly headers: [string, string][];
  readonly encoding?: string;
  readonly body: unknown;
  readonly body_base64?: string;
}

export let responseOf: (raw: RawResponse) => RestResponse;

/** HTTP response. `headerEntries` keeps repeated headers. */
export class RestResponse {
  readonly status: number;
  readonly headerEntries: ReadonlyArray<readonly [string, string]>;
  readonly headers: Headers;
  /** Body bytes from the REST driver. */
  readonly body: Uint8Array<ArrayBuffer>;

  static { responseOf = raw => new RestResponse(made, raw); }

  private constructor(token: typeof made, { status, headers, encoding, body, body_base64 }: RawResponse) {
    onlyLibrary(token, "a route gives each RestResponse");
    this.status = status;
    this.headerEntries = headers;
    this.headers = new Headers(headers);
    this.body = body_base64 !== undefined || encoding === "base64"
      ? Uint8Array.from(atob(body_base64 ?? String(body)), byte => byte.charCodeAt(0))
      : new TextEncoder().encode(encoding === "json" ? JSON.stringify(body) : String(body)) as Uint8Array<ArrayBuffer>;
  }

  /** The body as text. */
  text(): string { return new TextDecoder().decode(this.body); }
  /** The body as parsed JSON. */
  json(): JsonValue { return JSON.parse(this.text()); }
}

// SPDX-License-Identifier: MIT

import type { JsonValue } from "../model/index.mjs";
import type { DriverOptions } from "../adaptor/run.mjs";

/** Query arguments. Each name can occur only once. */
export type Query = URLSearchParams | Record<string, string | number | boolean>;

/**
 * Read-only catalogue route with its path parameters, on the connection of a driver. `RestDriver.route` makes it. The
 * options of each read have the providers, whose credentials function gives the password of the account.
 */
export class Route {
  #private;
  private constructor();
  /** Encode a v21 route template, its path parameters and a query as a request target. No I/O. */
  static requestTarget(template: string, parameters?: readonly string[], query?: Query): string;
  readonly template: string;
  readonly parameters: readonly string[];
  /** Read the collection or resource. */
  get(query?: Query, options?: DriverOptions): Promise<RestResponse>;
  /** Read the response headers. */
  head(query?: Query, options?: DriverOptions): Promise<RestResponse>;
  /** Read the methods that the device advertises for this route. */
  options(query?: Query, options?: DriverOptions): Promise<RestResponse>;
  /** Encode the request target. No I/O. */
  requestTarget(query?: Query): string;
}

/** HTTP response. `headerEntries` keeps repeated headers. */
export class RestResponse {
  readonly status: number;
  readonly headerEntries: ReadonlyArray<readonly [string, string]>;
  readonly headers: Headers;
  /** Body bytes from the REST driver. */
  readonly body: Uint8Array;
  text(): string;
  json(): JsonValue;
}

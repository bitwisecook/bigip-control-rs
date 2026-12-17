// SPDX-License-Identifier: MIT

import type { JsonValue } from "../model/index.mjs";
import type { AnyDriver, Driver, Read } from "../transport/index.mjs";

/** Query arguments. Each name can occur only once. */
export type Query = URLSearchParams | Record<string, string | number | boolean>;

/** Read-only catalogue route with its path parameters. */
export class Route<D extends AnyDriver = Driver> {
  readonly template: string;
  readonly parameters: readonly string[];
  /** Read the collection or resource. */
  get(query?: Query): Read<D, RestResponse>;
  /** Read the response headers. */
  head(query?: Query): Read<D, RestResponse>;
  /** Read the methods that the device advertises for this route. */
  options(query?: Query): Read<D, RestResponse>;
  /** Encode the request target without a connection to the device. */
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

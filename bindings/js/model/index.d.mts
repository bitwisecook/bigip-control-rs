// SPDX-License-Identifier: MIT

/** JSON value for fields that have a different schema for each object kind. */
export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };

/** Absolute folder path. `segments` does not include the partition, and `parent` is null at the partition root. */
export class Folder {
  constructor(path: string);
  readonly path: string;
  readonly partition: string;
  readonly segments: readonly string[];
  readonly parent: Folder | null;
  toString(): string;
}

/** Qualified object path. `resolve` starts a relative reference at the folder of this object. */
export class ObjectPath {
  constructor(path: string);
  readonly path: string;
  readonly name: string;
  readonly folder: Folder;
  readonly partition: string;
  resolve(reference: string | ObjectPath): ObjectPath;
  toString(): string;
}

/** Parsed BIG-IP endpoint. A part that the source does not have is null, and an explicit zero stays zero. */
export class Endpoint {
  private constructor();
  /** Parses an address with an optional folder, route domain and port. No I/O. */
  static parse(source: string): Endpoint;
  /** Parses a list of endpoints. No I/O. */
  static parseAll(sources: readonly string[]): Endpoint[];
  readonly source: string;
  readonly address: string;
  readonly family: 4 | 6 | null;
  readonly folder: Folder | null;
  readonly partition: string | null;
  readonly routeDomain: number | null;
  readonly port: number | null;
  readonly portSpelling: string | null;
  readonly ip: string | null;
  readonly hostname: string | null;
  /** One text for all endpoints that are equal, for the key of a Map. */
  get id(): string;
  /**
   * True if the folder, the address, the route domain and the port number are equal. The spelling does not count. No
   * route domain is not route domain 0.
   */
  equals(other: unknown): boolean;
  toString(): string;
  toJSON(): string;
}

/** Monitor policy as the binding protocol gives it. Only some modes have `minimum` and `monitors`. */
export type MonitorPolicyFields =
  | { mode: "inherit" | "disabled" }
  | { mode: "all_of"; monitors: string[] }
  | { mode: "at_least"; minimum: number; monitors: string[] };

/** Monitor policy of a pool. `minimum` is null unless `mode` is `at_least`. */
export class MonitorPolicy {
  private constructor();
  /** Parses a tmsh monitor expression, such as `min 1 of { /Common/tcp /Common/https }`. No I/O. */
  static parse(expression: string): MonitorPolicy;
  readonly mode: "inherit" | "disabled" | "all_of" | "at_least";
  readonly minimum: number | null;
  readonly monitors: readonly ObjectPath[];
}

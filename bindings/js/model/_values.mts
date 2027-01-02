// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The parsed values of the model: paths, endpoints and monitor policies.

import { offline } from "../adaptor/call.mjs";
import { argumentError } from "../adaptor/errors.mjs";
import { made, onlyLibrary } from "../internal.mjs";

/** JSON value for fields that have a different schema for each object kind. */
export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };

function pathParts(path: string, minimum: number): readonly string[] {
  if (typeof path !== "string") throw argumentError("a BIG-IP path is a string");
  const parts = path.split("/").slice(1);
  if (!path.startsWith("/") || parts.length < minimum || parts.some(part => !part || part === "." || part === "..")) {
    throw argumentError(`expected a qualified BIG-IP path: ${path}`);
  }
  return parts;
}

/** Absolute folder path. `segments` does not include the partition, and `parent` is null at the partition root. */
export class Folder {
  readonly path: string;
  readonly partition: string;
  readonly segments: readonly string[];

  constructor(path: string) {
    const [partition = "", ...segments] = pathParts(path, 1);
    this.path = path;
    this.partition = partition;
    this.segments = Object.freeze(segments);
    Object.freeze(this);
  }

  /** Parent folder, or null at the partition root. */
  get parent(): Folder | null {
    return this.segments.length ? new Folder(this.path.slice(0, this.path.lastIndexOf("/"))) : null;
  }

  toString(): string { return this.path; }
}

/** Qualified object path. `resolve` starts a relative reference at the folder of this object. */
export class ObjectPath {
  readonly path: string;
  readonly name: string;
  readonly folder: Folder;

  constructor(path: string) {
    this.name = pathParts(path, 2).at(-1) ?? "";
    this.path = path;
    this.folder = new Folder(path.slice(0, path.lastIndexOf("/")));
    Object.freeze(this);
  }

  get partition(): string { return this.folder.partition; }

  /** Resolve a reference. A relative reference starts at the folder of this object. */
  resolve(reference: string | ObjectPath): ObjectPath {
    if (reference instanceof ObjectPath) return reference;
    return new ObjectPath(reference.startsWith("/") ? reference : `${this.folder}/${reference}`);
  }

  toString(): string { return this.path; }
}

interface RawEndpoint {
  readonly address: string;
  readonly family: 4 | 6 | null;
  readonly folder: string | null;
  readonly route_domain: number | null;
  readonly port: number | null;
  readonly port_spelling: string | null;
}

/** Parsed BIG-IP endpoint. A part that the source does not have is null, and an explicit zero stays zero. */
export class Endpoint {
  readonly source: string;
  readonly address: string;
  readonly family: 4 | 6 | null;
  readonly folder: Folder | null;
  readonly routeDomain: number | null;
  readonly port: number | null;
  readonly portSpelling: string | null;

  /**
   * Parses an address with an optional folder, route domain and port, such as `/Common/192.0.2.10%1:443`. No I/O.
   * @throws `BigipError` if the endpoint is not valid.
   */
  static parse(source: string): Endpoint { return new Endpoint(made, source, offline("endpoint_parse", source)); }

  /**
   * Parses a list of endpoints. No I/O.
   * @throws `BigipError` if one endpoint is not valid.
   */
  static parseAll(sources: readonly string[]): Endpoint[] {
    if (sources.length === 0) return [];
    return offline<readonly RawEndpoint[]>("endpoint_parse", sources)
      .map((fields, index) => new Endpoint(made, sources[index] ?? "", fields));
  }

  private constructor(token: typeof made, source: string, fields: RawEndpoint) {
    onlyLibrary(token, "use Endpoint.parse(source)");
    this.source = source;
    this.address = fields.address;
    this.family = fields.family;
    this.folder = fields.folder === null ? null : new Folder(fields.folder);
    this.routeDomain = fields.route_domain;
    this.port = fields.port;
    this.portSpelling = fields.port_spelling;
    Object.freeze(this);
  }

  /** The address if it is an IP address, or null. */
  get ip(): string | null { return this.family === null ? null : this.address; }
  /** The address if it is a host name, or null. */
  get hostname(): string | null { return this.family === null ? this.address : null; }
  get partition(): string | null { return this.folder?.partition ?? null; }

  /** One text for all endpoints that are equal, for the key of a Map. */
  get id(): string { return JSON.stringify([this.folder?.path ?? null, this.address, this.routeDomain, this.port]); }

  /**
   * True if the folder, the address, the route domain and the port number are equal. The spelling does not count. No
   * route domain is not route domain 0.
   */
  equals(other: unknown): boolean { return other instanceof Endpoint && other.id === this.id; }

  toString(): string { return this.source; }
  toJSON(): string { return this.source; }
}

/** Where a monitor sends its probes, such as `*:80` or `192.0.2.5:*`. */
export class ProbeTarget {
  readonly source: string;
  /** The IP address, or null for the address of the member or the node that uses the monitor. */
  readonly address: string | null;
  readonly routeDomain: number | null;
  /** The port, or null for the port of the member. */
  readonly port: number | null;
  /** True if the text has no port, such as `*` for a monitor of the type `icmp`. */
  readonly bare: boolean;

  /**
   * Parses the destination of a monitor. No I/O.
   * @throws `BigipError` if the address is not valid, and `RangeError` if the port is not valid.
   */
  static parse(source: string): ProbeTarget { return new ProbeTarget(made, source); }

  private constructor(token: typeof made, source: string) {
    onlyLibrary(token, "use ProbeTarget.parse(source)");
    const leaf = source.slice(source.lastIndexOf("/") + 1);
    const six = leaf.startsWith("*.") || leaf.indexOf(":") !== leaf.lastIndexOf(":");
    const split = leaf.lastIndexOf(six ? "." : ":");
    const host = split < 0 ? leaf : leaf.slice(0, split);
    const port = split < 0 ? "*" : leaf.slice(split + 1);
    const endpoint = host === "*" ? null : Endpoint.parse(host);
    if (endpoint !== null && endpoint.ip === null || port !== "*" && !(/^\d+$/.test(port) && Number(port) <= 65535)) {
      throw new RangeError(`${source} is not the destination of a monitor`);
    }
    this.source = source;
    this.address = endpoint?.address ?? null;
    this.routeDomain = endpoint?.routeDomain ?? null;
    this.port = port === "*" ? null : Number(port);
    this.bare = split < 0;
    Object.freeze(this);
  }

  /** True if the address, the route domain and the port are equal. */
  equals(other: unknown): boolean {
    return other instanceof ProbeTarget && other.address === this.address && other.routeDomain === this.routeDomain
      && other.port === this.port && other.bare === this.bare;
  }

  toString(): string { return this.source; }
  toJSON(): string { return this.source; }
}

/** Monitor policy of a pool. `minimum` is null unless `mode` is `at_least`. */
export class MonitorPolicy {
  readonly mode: "inherit" | "disabled" | "all_of" | "at_least";
  readonly minimum: number | null;
  readonly monitors: readonly ObjectPath[];

  /**
   * Parses a tmsh monitor expression, such as `min 1 of { /Common/tcp /Common/https }`. No I/O.
   * @throws `BigipError` if the expression is not valid.
   */
  static parse(expression: string): MonitorPolicy { return new MonitorPolicy(made, offline("monitor_policy", expression)); }

  private constructor(
    token: typeof made,
    { mode, minimum = null, monitors = [] }: {
      mode: MonitorPolicy["mode"]; minimum?: number | null; monitors?: readonly string[];
    },
  ) {
    onlyLibrary(token, "use MonitorPolicy.parse(expression)");
    this.mode = mode;
    this.minimum = minimum;
    this.monitors = Object.freeze(monitors.map(path => new ObjectPath(path)));
    Object.freeze(this);
  }
}

// SPDX-License-Identifier: MIT

// The values that every layer uses. The package exports them through model/index.mjs.

import { offline } from "../adaptor/call.mjs";
import { argumentError } from "../adaptor/errors.mjs";

/** Absolute folder path. `segments` does not include the partition. */
export class Folder {
  constructor(path) {
    this.path = path;
    const [partition, ...segments] = pathParts(path, 1);
    this.partition = partition;
    this.segments = Object.freeze(segments);
    Object.freeze(this);
  }

  /** Parent folder, or null at the partition root. */
  get parent() {
    return this.segments.length ? new Folder(this.path.slice(0, this.path.lastIndexOf("/"))) : null;
  }

  toString() { return this.path; }
}

function pathParts(path, minimum) {
  const parts = path.split("/").slice(1);
  if (!path.startsWith("/") || parts.length < minimum || parts.some(part => !part || part === "." || part === "..")) {
    throw argumentError(`expected a qualified BIG-IP path: ${path}`);
  }
  return parts;
}

/** Qualified object path. It is the same for each driver. */
export class ObjectPath {
  constructor(path) {
    this.path = path;
    this.name = pathParts(path, 2).at(-1);
    this.folder = new Folder(path.slice(0, path.lastIndexOf("/")));
    Object.freeze(this);
  }

  get partition() { return this.folder.partition; }

  /** Resolve a reference. A relative reference starts at the folder of this object. */
  resolve(reference) {
    if (reference instanceof ObjectPath) return reference;
    return new ObjectPath(reference.startsWith("/") ? reference : `${this.folder}/${reference}`);
  }

  toString() { return this.path; }
}

const parsed = Symbol("parsed");

/** Parsed BIG-IP endpoint. An absent port or route domain is null, and an explicit zero stays zero. */
export class Endpoint {
  /**
   * Parses an address with an optional folder, route domain and port. No I/O.
   * @param {string} source Endpoint, such as `/Common/192.0.2.10%1:443`.
   * @returns {Endpoint}
   * @throws {BigipError} If the endpoint is not valid.
   */
  static parse(source) { return new Endpoint(parsed, source, offline("endpoint_parse", source)); }

  /**
   * Parses a list of endpoints. No I/O.
   * @param {string[]} sources Endpoints.
   * @returns {Endpoint[]}
   * @throws {BigipError} If one endpoint is not valid.
   */
  static parseAll(sources) {
    if (sources.length === 0) return [];
    return offline("endpoint_parse", sources).map((fields, index) => new Endpoint(parsed, sources[index], fields));
  }

  constructor(token, source, fields) {
    if (token !== parsed) throw argumentError("use Endpoint.parse(source)");
    this.source = source;
    this.address = fields.address;
    this.family = fields.family;
    this.folder = fields.folder === null ? null : new Folder(fields.folder);
    this.routeDomain = fields.route_domain;
    this.port = fields.port;
    this.portSpelling = fields.port_spelling;
    Object.freeze(this);
  }

  get ip() { return this.family === null ? null : this.address; }
  get hostname() { return this.family === null ? this.address : null; }
  get partition() { return this.folder?.partition ?? null; }

  /** One text for all endpoints that are equal, for the key of a Map. */
  get id() { return JSON.stringify([this.folder?.path ?? null, this.address, this.routeDomain, this.port]); }

  /**
   * True if the folder, the address, the route domain and the port number are equal. The spelling does not count. No
   * route domain is not route domain 0.
   * @param {unknown} other Another endpoint.
   * @returns {boolean}
   */
  equals(other) { return other instanceof Endpoint && other.id === this.id; }

  toString() { return this.source; }
  toJSON() { return this.source; }
}

/** Monitor policy of a pool. `minimum` is null unless `mode` is `at_least`. */
export class MonitorPolicy {
  /**
   * Parses a tmsh monitor expression, such as `min 1 of { /Common/tcp /Common/https }`. No I/O.
   * @param {string} expression Expression.
   * @returns {MonitorPolicy}
   * @throws {BigipError} If the expression is not valid.
   */
  static parse(expression) { return new MonitorPolicy(parsed, offline("monitor_policy", expression)); }

  constructor(token, { mode, minimum = null, monitors = [] }) {
    if (token !== parsed) throw argumentError("use MonitorPolicy.parse(expression)");
    /**
     * @type {"inherit"|"disabled"|"all_of"|"at_least"}
     * @readonly
     */
    this.mode = mode;
    /**
     * @type {number|null}
     * @readonly
     */
    this.minimum = minimum;
    /**
     * @type {ReadonlyArray<ObjectPath>}
     * @readonly
     */
    this.monitors = Object.freeze(monitors.map(path => new ObjectPath(path)));
    Object.freeze(this);
  }
}

// SPDX-License-Identifier: MIT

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
    throw new TypeError(`expected a qualified BIG-IP path: ${path}`);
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

/** Parsed BIG-IP endpoint. An absent port or route domain is null, and an explicit zero stays zero. */
export class Endpoint {
  constructor(source, fields) {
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

  toString() { return this.source; }
  toJSON() { return this.source; }
}

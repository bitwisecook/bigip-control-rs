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
  toString(): string;
  toJSON(): string;
}

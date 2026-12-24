// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The base of the generated classes of the model. Each generated module, such as `bigip-control/model/ltm`, has
// classes that extend these.

import type { Key } from "../adaptor/key.mjs";
import type { Field, ObservedObject, View } from "../adaptor/view.mjs";

/** What a program can do with the objects of a kind. */
export type Access = "manage" | "read" | "refer";

/** Something that gives the key of an object: a device of the main entry or of the sync entry. */
export interface KeySource {
  key(kind: string, path: string): Key;
}

/** Something that holds the edits: a transaction of the main entry or of the sync entry. */
export interface EditTarget {
  set(key: Key, path: readonly string[], value: string | number | bigint | boolean | readonly (string | number | bigint | boolean)[]): void;
  clear(key: Key, path: readonly string[]): void;
}

/** The parts of an object, such as the members of a pool, by name. */
export type Parts<T extends KindObject> = ReadonlyMap<string, T>;

/** A field of a list of links, such as the rules of a virtual server. */
export type Links = readonly string[];

/**
 * A value that names an object: a generated object, its key or its full path. An object or a key of a kind that the
 * field cannot name is a `TypeError`.
 */
export type LinkInput = KindObject | Key | string;

/**
 * An object of one kind, read from an observation of a view. A field gives null when it is not set or is null, and
 * throws `NotLoadedError` when the load did not read it.
 */
export class KindObject {
  /** Reads an observation of the kind of the class. A `TypeError` for an observation of another kind. */
  constructor(observation: ObservedObject);
  /** The kind, such as `ltm/pool`. */
  static readonly KIND: string;
  /** `manage`, `read` or `refer`. */
  static readonly ACCESS: Access;
  /** The key of the object of this kind at `path`. No I/O. */
  static keyOf(device: KeySource, path: string): Key;
  /** Each object of this kind in the view, by its full path. */
  static allIn<T extends KindObject>(this: new (observation: ObservedObject) => T, view: View): Map<string, T>;
  /** The key. */
  get key(): Key;
  /** The full path, such as `/Common/web`. */
  get name(): string;
  /** The observation that the object reads. */
  get observation(): ObservedObject;
  /** The state of a field by its catalogue name, such as `default-pool`. */
  fieldState(field: string): Field;
  toString(): string;
  /** The path and each field that has a value, by property name, with each `bigint` as text. */
  toJSON(): Record<string, unknown>;
}

/**
 * The changes to one object, held in a transaction. Set a field to set it, and call its `clear` method to clear it. An
 * edit holds only changes: read a field from the view.
 */
export class KindEdit {
  /** Edits the object of a key, of the kind of the class. */
  constructor(tx: EditTarget, key: Key);
  /** The kind, such as `ltm/pool`. */
  static readonly KIND: string;
  /** The key of the object. */
  get key(): Key;
  toString(): string;
}

/** The parts of an edited object, by name. */
export class PartsEdit<E extends KindEdit> {
  private constructor();
  /** The edit of one part, such as a member of a pool. */
  get(name: string): E;
}

/** The classes of one module of the catalogue, such as `ltm`, by name. */
export function classesOf(module: string): Readonly<Record<string, typeof KindObject | typeof KindEdit>>;

/** The digest of the compiled catalogue of the native module, as `sha256:` and hex. */
export function interfaceDigest(module: string): string;

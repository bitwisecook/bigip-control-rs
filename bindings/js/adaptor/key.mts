// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The key of an object.

import type { InspectOptionsStylized } from "node:util";
import { inspect, made, onlyLibrary } from "../internal.mjs";
import { argumentError } from "./errors.mjs";
import type { KeyTexts, RawKey } from "./host.mjs";

/** A key as JSON. The key of a part has its object as `parent`. */
export interface KeyRecord {
  readonly kind: string;
  readonly name: string;
  readonly parent?: KeyRecord;
}

/** The key of a record from the library. */
export let keyFrom: <K extends string>(raw: RawKey & { readonly kind: K }) => Key<K>;

/**
 * The key of an object: its kind in catalogue form, such as `ltm/pool`, and its full name. The key of a part also has
 * the key of its object. The type has the kind, so a function can take only a `Key<"ltm/pool">`.
 */
export class Key<K extends string = string> {
  readonly #kind: K;
  readonly #name: string;
  readonly #parent: Key | null;

  static {
    keyFrom = ({ kind, name, parent }) => new Key(made, kind, name as string, parent ? keyFrom(parent) : null);
  }

  private constructor(token: typeof made, kind: K, name: string, parent: Key | null) {
    onlyLibrary(token, "use device.key(kind, path) to make a key");
    this.#kind = kind;
    this.#name = name;
    this.#parent = parent;
    Object.freeze(this);
  }

  /** True for a key that the library made. */
  static isKey(value: unknown): value is Key { return value !== null && typeof value === "object" && #kind in value; }

  /** Catalogue kind, such as `ltm/pool`. */
  get kind(): K { return this.#kind; }
  /** Full name, such as `/Common/web`. */
  get name(): string { return this.#name; }
  /** The key of the object that has a part, or null for a key of no part. */
  get parent(): Key | null { return this.#parent; }
  /**
   * The key of a part, such as a member of a pool: `ltm/pool/members` and `/Common/web1:80`. `tx.add` and `tx.delete`
   * take it. No I/O.
   */
  part<P extends `${K}/${string}`>(kind: P, name: string): Key<P> {
    return new Key(made, String(kind) as P, String(name), this);
  }
  /** True if the other key names the same object, or the same part of the same object. */
  equals(other: unknown): boolean { return Key.isKey(other) && lookupName(other) === lookupName(this); }
  toString(): string { return `${this.#kind} ${this.#name}`; }
  toJSON(): KeyRecord {
    const own = { kind: this.#kind, name: this.#name };
    return this.#parent === null ? own : { ...own, parent: this.#parent.toJSON() };
  }
  /** @internal */
  [inspect](_: number, options: InspectOptionsStylized): string { return options.stylize(`Key ${this}`, "special"); }
}

export function keyOf(value: unknown): Key {
  if (!Key.isKey(value)) throw argumentError("expected a Key from device.key(kind, path)");
  return value;
}

/** The kind and the name of the object of a key, then those of a part of it, and so on. */
export const keyTexts = (key: Key): KeyTexts => [...(key.parent === null ? [] : keyTexts(key.parent)), key.kind, key.name];

export const keysOf = (keys: Iterable<Key>): readonly KeyTexts[] => [...keys].map(key => keyTexts(keyOf(key)));

export const lookupName = (key: Key): string => keyTexts(key).join("\u0000");

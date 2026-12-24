// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The key of an object, and the token that only the classes of the adaptor give to their constructors.

import { inspect } from "../internal.mjs";
import { argumentError } from "./errors.mjs";

export const keyBrand = Symbol("key");

/**
 * The key of an object: its kind in catalogue form, such as `ltm/pool`, and its full name. The key of a part also has
 * the key of its object.
 */
export class Key {
  #kind;
  #name;
  #parent;

  /** Use `device.key(kind, path)`. */
  constructor(token, kind, name, parent = null) {
    if (token !== keyBrand) throw argumentError("use device.key(kind, path) to make a key");
    this.#kind = kind;
    this.#name = name;
    this.#parent = parent;
    Object.freeze(this);
  }

  /** True for a key that the library made. */
  static isKey(value) { return value !== null && typeof value === "object" && #kind in value; }

  /** Catalogue kind, such as `ltm/pool`. */
  get kind() { return this.#kind; }
  /** Full name, such as `/Common/web`. */
  get name() { return this.#name; }
  /** The key of the object that has a part, or null for a key of no part. */
  get parent() { return this.#parent; }
  /**
   * The key of a part, such as a member of a pool: `ltm/pool/members` and `/Common/web1:80`. `tx.add` and `tx.delete`
   * take it. No I/O.
   */
  part(kind, name) { return new Key(keyBrand, String(kind), String(name), this); }
  /** True if the other key names the same object, or the same part of the same object. */
  equals(other) { return Key.isKey(other) && lookupName(other) === lookupName(this); }
  toString() { return `${this.#kind} ${this.#name}`; }
  [inspect](_, options) { return options.stylize(`Key ${this}`, "special"); }
  toJSON() {
    const own = { kind: this.#kind, name: this.#name };
    return this.#parent === null ? own : { ...own, parent: this.#parent.toJSON() };
  }
}

export function keyOf(value) {
  if (!Key.isKey(value)) throw argumentError("expected a Key from device.key(kind, path)");
  return value;
}

/** The key of a record from the library: `{ kind, name, parent }`. */
export const keyFrom = ({ kind, name, parent }) => new Key(keyBrand, kind, name, parent ? keyFrom(parent) : null);

/** The kind and the name of the object of a key, then those of a part of it, and so on. */
export const keyTexts = key => [...(key.parent === null ? [] : keyTexts(key.parent)), key.kind, key.name];

export const lookupName = key => keyTexts(key).join("\u0000");

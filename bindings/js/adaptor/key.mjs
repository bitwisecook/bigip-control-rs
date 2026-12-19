// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The key of an object, and the token that only the classes of the adaptor give to their constructors.

export const keyBrand = Symbol("key");

/** The key of an object: its kind in catalogue form, such as `ltm/pool`, and its full name. */
export class Key {
  #kind;
  #name;

  /** Use `device.key(kind, path)`. */
  constructor(token, kind, name) {
    if (token !== keyBrand) throw new TypeError("use device.key(kind, path) to make a key");
    this.#kind = kind;
    this.#name = name;
    Object.freeze(this);
  }

  /** True for a key that the library made. */
  static isKey(value) { return value !== null && typeof value === "object" && #kind in value; }

  /** Catalogue kind, such as `ltm/pool`. */
  get kind() { return this.#kind; }
  /** Full name, such as `/Common/web`. */
  get name() { return this.#name; }
  /** True if the other key names the same object. */
  equals(other) { return Key.isKey(other) && other.kind === this.#kind && other.name === this.#name; }
  toString() { return `${this.#kind} ${this.#name}`; }
  toJSON() { return { kind: this.#kind, name: this.#name }; }
}

export function keyOf(value) {
  if (!Key.isKey(value)) throw new TypeError("expected a Key from device.key(kind, path)");
  return value;
}

export const lookupName = key => `${key.kind}\u0000${key.name}`;

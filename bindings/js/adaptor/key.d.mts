// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The key of an object.

/** The key of an object: its kind in catalogue form, such as `ltm/pool`, and its full name. */
export class Key {
  private constructor();
  /** True for a key that the library made. */
  static isKey(value: unknown): value is Key;
  /** Catalogue kind, such as `ltm/pool`. */
  readonly kind: string;
  /** Full name, such as `/Common/web`. */
  readonly name: string;
  /** True if the other key names the same object. */
  equals(other: unknown): boolean;
  toString(): string;
  toJSON(): { kind: string; name: string };
}

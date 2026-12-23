// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The key of an object.

/** A key as JSON. The key of a part has its object as `parent`. */
export interface KeyRecord {
  readonly kind: string;
  readonly name: string;
  readonly parent?: KeyRecord;
}

/**
 * The key of an object: its kind in catalogue form, such as `ltm/pool`, and its full name. The key of a part also has
 * the key of its object.
 */
export class Key {
  private constructor();
  /** True for a key that the library made. */
  static isKey(value: unknown): value is Key;
  /** Catalogue kind, such as `ltm/pool`. */
  readonly kind: string;
  /** Full name, such as `/Common/web`. */
  readonly name: string;
  /** The key of the object that has a part, or null for a key of no part. */
  readonly parent: Key | null;
  /**
   * The key of a part, such as a member of a pool: `ltm/pool/members` and `/Common/web1:80`. `tx.add` and `tx.delete`
   * take it. No I/O.
   */
  part(kind: string, name: string): Key;
  /** True if the other key names the same object, or the same part of the same object. */
  equals(other: unknown): boolean;
  toString(): string;
  toJSON(): KeyRecord;
}

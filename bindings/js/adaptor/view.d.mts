// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A loaded view, its observed objects, and the values of their fields.

import type { Key, KeyRecord } from "./key.mjs";

/** A value of a field in a view or a preview. A 64-bit integer is an exact `bigint`. */
export type Value =
  | { readonly type: "text" | "address" | "endpoint"; readonly value: string }
  | { readonly type: "integer"; readonly value: bigint }
  | { readonly type: "flag"; readonly value: boolean }
  | { readonly type: "list"; readonly items: readonly Value[]; readonly text: string | null };

/** One field of an observed object. Test `state` first: only a known field has a value. */
export type Field =
  | { readonly name: string; readonly state: "known"; readonly value: Value }
  | { readonly name: string; readonly state: "null" | "unset" | "unread" }
  | { readonly name: string; readonly state: "opaque"; readonly text: string | null };

/** The facts about one object from one source. It never changes, and access does no I/O. */
export class ObservedObject {
  private constructor();
  readonly key: Key;
  /** Source of the facts, such as `rest` or `archive`. */
  readonly source: string;
  readonly presence: "present" | "absent" | "unknown";
  /** Revision of the object, or null. */
  readonly revision: bigint | null;
  /** Each field that the source gave, by catalogue name. */
  readonly fields: ReadonlyMap<string, Field>;
  /** Parts, such as the members of a pool, by name. */
  readonly parts: ReadonlyMap<string, ObservedObject>;
  /**
   * The driver of each field that another driver of the device gave, because the driver of `source` does not give
   * it.
   */
  readonly sources: ReadonlyMap<string, string>;
  /**
   * Each field that another driver gives with a different value: the driver and its value. The field keeps the value
   * of the first driver.
   */
  readonly differences: ReadonlyMap<string, readonly SourceValue[]>;
  /** A field by catalogue name. A field that the source did not give is `unread`. */
  field(name: string): Field;
  /** The driver that gave a field: `source`, or another driver of the device. */
  sourceOf(name: string): string;
  /** The properties, with each `bigint` as text and each map as an object. */
  toJSON(): ObservedObjectRecord;
}

/** A value as JSON. An integer is its digits as text, so no digit is lost. */
export type ValueRecord =
  | { readonly type: "text" | "address" | "endpoint" | "integer"; readonly value: string }
  | { readonly type: "flag"; readonly value: boolean }
  | { readonly type: "list"; readonly items: readonly ValueRecord[]; readonly text: string | null };

/** A field as JSON. */
export type FieldRecord =
  | { readonly name: string; readonly state: "known"; readonly value: ValueRecord }
  | { readonly name: string; readonly state: "null" | "unset" | "unread" }
  | { readonly name: string; readonly state: "opaque"; readonly text: string | null };

/** An observed object as JSON. */
export interface ObservedObjectRecord {
  readonly key: KeyRecord;
  readonly source: string;
  readonly presence: "present" | "absent" | "unknown";
  readonly revision: string | null;
  readonly fields: Readonly<Record<string, FieldRecord>>;
  readonly parts: Readonly<Record<string, ObservedObjectRecord>>;
  readonly sources: Readonly<Record<string, string>>;
  readonly differences: Readonly<Record<string, readonly { readonly source: string; readonly field: FieldRecord }[]>>;
}

/** A view as JSON. */
export interface ViewRecord {
  readonly authority: string;
  readonly objects: readonly ObservedObjectRecord[];
}

/** The value of a field from one driver of a device. */
export interface SourceValue {
  /** The driver, such as `rest` or `tmsh`. */
  readonly source: string;
  readonly field: Field;
}

/** One field that two drivers of a device give with different values. */
export interface SourceDifference {
  /** The object or the part. */
  readonly key: Key;
  /** The catalogue name of the field. */
  readonly field: string;
  /** The value that the view keeps, or null. */
  readonly kept: Field | null;
  /** The driver of the kept value: the first driver in the order of the drivers of the authority. */
  readonly source: string;
  /** The value of each other driver. */
  readonly others: readonly SourceValue[];
}

/**
 * A loaded view. It never changes, and access does no I/O. Iteration gives each object in key order. A view from a
 * load also keeps the native view, for the `expected` of `device.adopt`.
 */
export class View implements Iterable<ObservedObject> {
  private constructor();
  readonly authority: string;
  readonly size: number;
  get(key: Key): ObservedObject | undefined;
  has(key: Key): boolean;
  keys(): Key[];
  values(): ObservedObject[];
  [Symbol.iterator](): Iterator<ObservedObject>;
  /**
   * Each field that two drivers of the device give with different values, in key order, the parts after their
   * object.
   */
  differences(): readonly SourceDifference[];
  /** The authority and the objects, with each `bigint` as text. */
  toJSON(): ViewRecord;
}

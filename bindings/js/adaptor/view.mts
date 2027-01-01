// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A loaded view, its observed objects, and the values of their fields.

import type { InspectOptionsStylized } from "node:util";
import { native, unwrap } from "./call.mjs";
import { argumentError } from "./errors.mjs";
import { FixedMap, frozen, inspect, mark, plainOf, shown } from "../internal.mjs";
import type { Inspect } from "../internal.mjs";
import type { ObjectIndex, RawDifference, RawObject, RawView, ViewHandle } from "./host.mjs";
import { Key, keyFrom, keyOf, lookupName } from "./key.mjs";
import type { KeyRecord } from "./key.mjs";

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

/** Object classification and any marker evidence from the source. */
export type ObjectClassification<Revision = bigint> =
  | { readonly kind: "unknown" }
  | {
    readonly kind: "system" | "user";
    readonly field: string;
    readonly source: string;
    readonly revision: Revision | null;
  };

/** An observed object as JSON. */
export interface ObservedObjectRecord {
  readonly key: KeyRecord;
  readonly source: string;
  readonly presence: "present" | "absent" | "unknown";
  readonly revision: string | null;
  readonly classification: ObjectClassification<string>;
  readonly fields: Readonly<Record<string, FieldRecord>>;
  readonly parts: Readonly<Record<string, ObservedObjectRecord>>;
  readonly blocks: Readonly<Record<string, readonly ObservedObjectRecord[]>>;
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

/** The differences of each key, and of each field of it. */
type Differences = ReadonlyMap<string, ReadonlyMap<string, readonly SourceValue[]>>;

/** The value of a field for `console.log`. The library never gives the text of a secret field. */
function shownField(field: Field): unknown {
  switch (field.state) {
    case "known": return shownValue(field.value);
    case "null": return null;
    case "opaque": return mark(`<opaque ${field.text}>`);
    default: return mark(`<${field.state}>`);
  }
}

const shownValue = (value: Value): unknown => (value.type === "list" ? value.items.map(shownValue) : value.value);

/** The place of an object in the native view of its load, for its links. */
export interface Place {
  readonly view: ViewHandle;
  readonly index: ObjectIndex;
  /** The object that has this part, or null. */
  readonly parent: ObservedObject | null;
  /** The object or the part of a key, also of a part. */
  find(key: Key): ObservedObject | undefined;
}

/** The place of an object, or null if its view is not from a load. */
export let placeOf: (observed: ObservedObject) => Place | null;

let observedOf: (raw: RawObject, differences: Differences, place: Place | null) => ObservedObject;

/** Copies an observation without retaining a device or view handle. @internal */
export function copiedObservation(raw: RawObject): ObservedObject {
  return observedOf(raw, new Map(), null);
}

/** The facts about one object from one source. It never changes, and access does no I/O. */
export class ObservedObject {
  readonly #place: Place | null;
  readonly key: Key;
  /** Source of the facts, such as `rest` or `archive`. */
  readonly source: string;
  /** `present`, `absent`, or `unknown` if no source can tell. */
  readonly presence: "present" | "absent" | "unknown";
  /** Revision of the object, or null. */
  readonly revision: bigint | null;
  /** Classification from the pinned observation, also on projected inventory rows. */
  readonly classification: ObjectClassification;
  /** Each field that the source gave, by catalogue name. */
  readonly fields: ReadonlyMap<string, Field>;
  /** Parts, such as the members of a pool, by name. */
  readonly parts: ReadonlyMap<string, ObservedObject>;
  /** The nested blocks of each field that has some, such as `explicit-proxy` of an HTTP profile, in order. */
  readonly blocks: ReadonlyMap<string, readonly ObservedObject[]>;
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

  static {
    observedOf = (raw, differences, place) => new ObservedObject(raw, differences, place);
    placeOf = observed => observed.#place;
  }

  private constructor(raw: RawObject, differences: Differences, place: Place | null) {
    this.#place = place;
    this.key = keyFrom(raw.key);
    this.source = raw.source;
    this.presence = raw.presence;
    this.revision = raw.revision;
    this.classification = frozen(raw.classification ?? { kind: "unknown" });
    this.fields = new FixedMap(raw.fields.map(field => [field.name, frozen(field)]));
    this.parts = new FixedMap(raw.parts.map(([name, part], index) => [name, new ObservedObject(part, differences,
      place && { ...place, index: [...place.index, index], parent: this })]));
    this.blocks = new FixedMap((raw.blocks ?? []).map(([field, blocks]) => [field, Object.freeze(blocks.map(
      (block, index) => new ObservedObject(block, differences,
        place && { ...place, index: [...place.index, field, index], parent: this })))]));
    this.sources = new FixedMap(raw.sources);
    this.differences = differences.get(lookupName(this.key)) ?? new FixedMap();
    Object.freeze(this);
  }

  /** A field by catalogue name. A field that the source did not give is `unread`. */
  field(name: string): Field { return this.fields.get(name) ?? Object.freeze({ name, state: "unread" }); }
  /** The driver that gave a field: `source`, or another driver of the device. */
  sourceOf(name: string): string { return this.sources.get(name) ?? this.source; }
  /** The properties, with each `bigint` as text and each map as an object. */
  toJSON(): ObservedObjectRecord { return plainOf({ ...this }) as ObservedObjectRecord; }
  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown(`${this.presence === "present" ? "" : `${this.presence} `}${this.key}`, () => ({
      ...Object.fromEntries([...this.fields].filter(([, { state }]) => state !== "unset")
        .map(([name, field]) => [name, shownField(field)])),
      ...Object.fromEntries(this.blocks),
      ...(this.parts.size === 0 ? {} : { parts: [...this.parts.values()] }),
    }), depth, options, show);
  }
}

/**
 * The differences of a view, one for each field of each key. The library gives one entry for each other driver of
 * each field, in order, so the entries of one field are next to each other.
 */
function sourceDifferences(raw: readonly RawDifference[]): readonly SourceDifference[] {
  const list: (SourceDifference & { readonly others: SourceValue[] })[] = [];
  for (const entry of raw) {
    const other = Object.freeze({ source: entry.source, field: frozen(entry.other) });
    const last = list.at(-1);
    const key = keyFrom(entry.key);
    if (last !== undefined && last.key.equals(key) && last.field === entry.field) {
      last.others.push(other);
    } else {
      list.push({ key, field: entry.field, kept: frozen(entry.kept), source: entry.keptSource, others: [other] });
    }
  }
  return Object.freeze(list.map(difference => {
    Object.freeze(difference.others);
    return Object.freeze(difference);
  }));
}

/** The function of a class that gives the object of an observation. So a view needs no import of the model. */
export const typed = Symbol("bigip-control typed object");

/** A class of the model, such as `ltm.Pool`. */
export type ObjectClass<T> = (new (observation: ObservedObject) => T) & { readonly KIND: string };

/** The kind of an object, if its class says it. */
type KindOf<T> = T extends { readonly kind: infer K extends string } ? K : string;

function readerOf<T>(Class: ObjectClass<T>, call: string): (observation: ObservedObject) => T {
  const read = (Class as { [typed]?: (observation: ObservedObject) => T } | null | undefined)?.[typed];
  if (read === undefined || !Class.KIND) {
    throw argumentError(`view.${call} takes a class such as ltm.Pool; view.observation(key) needs no class`);
  }
  return read;
}

/** Each part and each nested block of an object, at each depth, by the text of its key. */
const partsOf = (observed: ObservedObject): [string, ObservedObject][] =>
  [...observed.parts.values(), ...[...observed.blocks.values()].flat()]
    .flatMap(part => [[lookupName(part.key), part], ...partsOf(part)]);

export let viewOf: (raw: RawView) => View;

/** The native view of a View from a load, or null. */
export let nativeView: (view: View) => ViewHandle | null;

/**
 * Holds the immutable observations from a load. Reading the view does not contact its source.
 *
 * @remarks
 * {@link View.observation} returns `undefined` when the view has no entry for the key.
 * For an entry that exists, check {@link ObservedObject.presence} to distinguish a present,
 * absent or unknown object. Inspect the state of a field before you use its value.
 * Use {@link View.differences} when more than one source gave a different value.
 * Iterate in key order. Load again from the device or archive driver to get newer evidence.
 *
 * <a id="view-evidence-diagram"></a>
 *
 * [![An explicit load returns evidence for one view.](../../../docs/guides/observation-flow.svg)](https://bitwisecook.github.io/bigip-control-rs/docs/design/object-model.html#observation-flow-diagram)
 *
 * [Observation](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Observation) ·
 * [Read evidence and draft changes](https://bitwisecook.github.io/bigip-control-rs/docs/design/object-model.html#read-evidence-and-draft-changes)
 *
 * <a id="example"></a>
 *
 * ### Read a saved observation
 * Use a loaded `view` and the key of the saved listener. This lookup runs
 * synchronously in Node.js and the browser.
 *
 * ```typescript
 * const observation = view.observation(key);
 * console.log(observation?.presence);
 * ```
 *
 * Expect `present` for `/Tenant/App/checkout` in the shared SCF.
 * [Complete Node.js example](https://bitwisecook.github.io/bigip-control-rs/bindings/js/examples/adaptor/archive-evidence.mts) ·
 * [Complete browser scenario](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/archive-observation.html#run-the-complete-browser-example)
 */
export class View implements Iterable<ObservedObject> {
  readonly #objects: ReadonlyMap<string, ObservedObject>;
  /** Each part of each object, from the first use of a key of a part. */
  #parts: ReadonlyMap<string, ObservedObject> | null = null;
  readonly #differences: readonly SourceDifference[];
  readonly #handle: ViewHandle | null;
  readonly #readAt: number | null;
  readonly authority: string;

  static {
    viewOf = raw => new View(raw);
    nativeView = view => view.#handle;
  }

  private constructor(raw: RawView) {
    this.#handle = raw.handle ?? null;
    this.#readAt = raw.readAt ?? null;
    this.authority = raw.authority;
    this.#differences = sourceDifferences(raw.differences ?? []);
    const byKey = new Map<string, [string, readonly SourceValue[]][]>();
    for (const { key, field, others } of this.#differences) {
      const name = lookupName(key);
      const found = byKey.get(name) ?? [];
      found.push([field, others]);
      byKey.set(name, found);
    }
    const differences = new Map([...byKey].map(([name, fields]) => [name, new FixedMap(fields)]));
    const view = this.#handle;
    const find = (key: Key): ObservedObject | undefined => this.observation(key);
    const objects = raw.observations.map((observed, index) =>
      observedOf(observed, differences, view && { view, index: [index], parent: null, find }));
    this.#objects = new Map(objects.map(observed => [lookupName(observed.key), observed]));
    Object.freeze(this);
  }

  /**
   * The time of the oldest answer in the view, or null if the source does not tell it. Without a kept answer, it is
   * the time of the load.
   */
  get readAt(): Date | null { return this.#readAt === null ? null : new Date(this.#readAt); }
  /** Number of objects. */
  get size(): number { return this.#objects.size; }
  /**
   * The object of a class at a full path or of a key, such as `view.get(ltm.Pool, "/Common/web")`. The result is
   * undefined if the device does not have the object. A `NotLoadedError` tells that the load did not read it, or
   * that the load cannot tell: only a load of the key, or a load with `whole`, shows that an object is not there.
   */
  get<T>(Class: ObjectClass<T>, at: string | Key<KindOf<T>>): T | undefined {
    const read = readerOf(Class, "get");
    const key = Key.isKey(at) ? at : keyFrom({ kind: Class.KIND, name: String(at) });
    if (key.kind !== Class.KIND) throw argumentError(`${Class.name} is ${Class.KIND}, not ${key.kind}`);
    const found = this.observation(key);
    if (found?.presence === "present") return read(found);
    if (this.#handle !== null) unwrap(native().viewCheckObject(this.#handle, key.kind, key.name));
    return undefined;
  }
  /**
   * Each object of a class, by its full path. It throws if the device refused the kind, or if the load did not read
   * the kind. So an empty map always means that the device has no such object.
   */
  all<T>(Class: ObjectClass<T>): Map<string, T> {
    const read = readerOf(Class, "all");
    if (this.#handle !== null) unwrap(native().viewCheckKind(this.#handle, Class.KIND));
    const found = this.values().filter(({ key, presence }) => key.kind === Class.KIND && presence === "present");
    return new Map(found.map(observation => [observation.key.name, read(observation)]));
  }
  /**
   * What the source gave for the object or the part of a key, also for an object that is `absent`. The result is
   * undefined if the view has nothing about it.
   */
  observation(key: Key): ObservedObject | undefined {
    if (keyOf(key).parent === null) return this.#objects.get(lookupName(key));
    this.#parts ??= new Map([...this.#objects.values()].flatMap(partsOf));
    return this.#parts.get(lookupName(key));
  }
  /** True if the view has the object or the part of the key, and the device has it too. */
  has(key: Key): boolean { return this.observation(key)?.presence === "present"; }
  /** The keys, in key order. */
  keys(): Key[] { return [...this.#objects.values()].map(observed => observed.key); }
  /** What the source gave for each object, in key order. */
  values(): ObservedObject[] { return [...this.#objects.values()]; }
  [Symbol.iterator](): Iterator<ObservedObject> { return this.#objects.values(); }
  /**
   * Each field that two drivers of the device give with different values, in key order, the parts after their
   * object. The view keeps the value of `source`, the first driver in the order of the profile.
   */
  differences(): readonly SourceDifference[] { return this.#differences; }
  /** The authority and the objects, with each `bigint` as text. */
  toJSON(): ViewRecord { return { authority: this.authority, objects: this.values().map(observed => observed.toJSON()) }; }
  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown(`View ${this.authority}`, () => this.values(), depth, options, show);
  }
}

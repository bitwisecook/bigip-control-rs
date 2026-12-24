// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A loaded view and its observed objects. They never change, and access does no I/O.

import { frozen, inspect, mark, plainOf, shownAs } from "../internal.mjs";
import { keyFrom, keyOf, lookupName } from "./key.mjs";
import { argumentError } from "./errors.mjs";

const noDifferences = new Map();

/** The value of a field for `console.log`. The library never gives the text of a secret field. */
function shownField(field) {
  switch (field.state) {
    case "known": return shownValue(field.value);
    case "null": return null;
    case "opaque": return mark(`<opaque ${field.text}>`);
    default: return mark(`<${field.state}>`);
  }
}

const shownValue = value => (value.type === "list" ? value.items.map(shownValue) : value.value);

const showObject = shownAs(
  observed => `${observed.presence === "present" ? "" : `${observed.presence} `}${observed.key}`,
  observed => ({
    ...Object.fromEntries([...observed.fields].filter(([, { state }]) => state !== "unset")
      .map(([name, field]) => [name, shownField(field)])),
    ...(observed.parts.size === 0 ? {} : { parts: [...observed.parts.values()] }),
  }),
);

/** The facts about one object from one source. It never changes, and access does no I/O. */
export class ObservedObject {
  /** `differences` has the differences of each key, from the view. */
  constructor(raw, differences = noDifferences) {
    /** @readonly */
    this.key = keyFrom(raw.key);
    /** Source of the facts, such as `rest` or `archive`. @readonly */
    this.source = raw.source;
    /** `present`, `absent`, or `unknown` if no source can tell. @readonly */
    this.presence = raw.presence;
    /** Revision of the object, or null. @readonly */
    this.revision = raw.revision;
    /** Each field that the source gave, by catalogue name. @readonly */
    this.fields = new ReadonlyMap(raw.fields.map(field => [field.name, frozen(field)]));
    /** Parts, such as the members of a pool, by name. @readonly */
    this.parts = new ReadonlyMap(raw.parts.map(([name, part]) => [name, new ObservedObject(part, differences)]));
    /**
     * The driver of each field that another driver of the device gave, because the driver of `source` does not give
     * it. @readonly
     */
    this.sources = new ReadonlyMap(raw.sources ?? []);
    /**
     * Each field that another driver gives with a different value: each `{ source, field }`, with the driver and its
     * value. The field keeps the value of the first driver. @readonly
     */
    this.differences = differences.get(lookupName(this.key)) ?? new ReadonlyMap([]);
    Object.freeze(this);
  }

  /** A field by catalogue name. A field that the source did not give is `unread`. */
  field(name) { return this.fields.get(name) ?? Object.freeze({ name, state: "unread" }); }
  /** The driver that gave a field: `source`, or another driver of the device. */
  sourceOf(name) { return this.sources.get(name) ?? this.source; }
  /** The properties, with each `bigint` as text and each map as an object. */
  toJSON() { return plainOf({ ...this }); }
  /** `console.log` shows each field that is set, with its value or its state. */
  [inspect](...args) { return showObject.apply(this, args); }
}

/**
 * The differences of a view, one for each field of each key. The library gives one entry for each other driver of
 * each field, in order, so the entries of one field are next to each other.
 */
function sourceDifferences(raw) {
  const list = [];
  for (const entry of raw ?? []) {
    const other = Object.freeze({ source: entry.source, field: frozen(entry.other) });
    const last = list.at(-1);
    const key = keyFrom(entry.key);
    if (last !== undefined && last.key.equals(key) && last.field === entry.field) {
      last.others.push(other);
      continue;
    }
    list.push({
      key,
      field: entry.field,
      kept: entry.kept === null ? null : frozen(entry.kept),
      source: entry.keptSource,
      others: [other],
    });
  }
  return Object.freeze(list.map(difference => {
    Object.freeze(difference.others);
    return Object.freeze(difference);
  }));
}

const sealed = new WeakSet();

/** A map that cannot change. */
class ReadonlyMap extends Map {
  constructor(entries) {
    super(entries);
    sealed.add(this);
    Object.freeze(this);
  }

  set(key, value) {
    if (sealed.has(this)) throw argumentError("a view cannot change");
    return super.set(key, value);
  }

  delete() { throw argumentError("a view cannot change"); }
  clear() { throw argumentError("a view cannot change"); }
}

const showView = shownAs(view => `View ${view.authority}`, view => view.values());

/** The native view of a View from a load, or null. */
export let nativeView;

/**
 * A loaded view. It never changes, and access does no I/O. Iteration gives each object in key order. A view from a
 * load also keeps the native view for `device.statistics` and the `expected` of `device.adopt`.
 */
export class View {
  #objects;
  #differences;
  #handle;

  static {
    nativeView = view => view.#handle;
  }

  constructor(raw) {
    this.#handle = raw.handle ?? null;
    /** @readonly */
    this.authority = raw.authority;
    this.#differences = sourceDifferences(raw.differences);
    const byKey = new Map();
    for (const difference of this.#differences) {
      const name = lookupName(difference.key);
      if (!byKey.has(name)) byKey.set(name, []);
      byKey.get(name).push([difference.field, difference.others]);
    }
    const differences = new Map([...byKey].map(([name, fields]) => [name, new ReadonlyMap(fields)]));
    const objects = raw.observations.map(observed => new ObservedObject(observed, differences));
    this.#objects = new Map(objects.map(observed => [lookupName(observed.key), observed]));
    Object.freeze(this);
  }

  /** Number of objects. */
  get size() { return this.#objects.size; }
  /** The object of a key, or undefined if the view does not have it. */
  get(key) { return this.#objects.get(lookupName(keyOf(key))); }
  /** True if the view has the object of the key. */
  has(key) { return this.#objects.has(lookupName(keyOf(key))); }
  /** The keys, in key order. */
  keys() { return [...this.#objects.values()].map(observed => observed.key); }
  /** The objects, in key order. */
  values() { return [...this.#objects.values()]; }
  [Symbol.iterator]() { return this.#objects.values(); }
  /**
   * Each field that two drivers of the device give with different values, in key order, the parts after their
   * object: `{ key, field, kept, source, others }`. The view keeps the value of `source`, the first driver in the
   * order of the profile.
   */
  differences() { return this.#differences; }
  /** The authority and the objects, with each `bigint` as text. */
  toJSON() { return { authority: this.authority, objects: this.values().map(observed => observed.toJSON()) }; }
  /** `console.log` shows the objects. */
  [inspect](...args) { return showView.apply(this, args); }
}

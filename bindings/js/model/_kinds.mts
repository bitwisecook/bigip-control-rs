// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The base of the generated classes of the model.
//
// `bigip-control-generate js` writes one module for each module of the catalogue, such as `bigip-control/model/ltm`:
// a table of its kinds and their fields. `define` builds the classes from the table. Each kind has a class that reads
// an object of a view, and each kind that the library can manage also has an edit class. Each field is a getter on the
// prototype, and each object is frozen: there are no proxies and no dynamic properties. No import loads the native
// module.

import { createRequire } from "node:module";
import type { InspectOptionsStylized } from "node:util";
import { native, unwrap } from "../adaptor/call.mjs";
import { argumentError, isBigipError, localError, makeError } from "../adaptor/errors.mjs";
import type { NativeError } from "../adaptor/errors.mjs";
import type { RawKey, RawLink } from "../adaptor/host.mjs";
import { Key, keyFrom } from "../adaptor/key.mjs";
import type { Edits, FieldInput } from "../adaptor/transaction.mjs";
import { ObservedObject, nativeView, placeOf } from "../adaptor/view.mjs";
import type { Place } from "../adaptor/view.mjs";
export type { VariableRange, VariableValue } from "./_variables.mjs";
import { variableRange, variableValue } from "./_variables.mjs";
import type { Field, Value, View } from "../adaptor/view.mjs";
import { FixedMap, inspect, mark, plainOf, shown } from "../internal.mjs";
import type { Inspect } from "../internal.mjs";
import { SecretToken } from "../secret/secret.mjs";
import { MODULES } from "./_catalogue.mjs";
import type { KindName } from "./_catalogue.mjs";
import { Endpoint, MonitorPolicy } from "./_values.mjs";

export { Endpoint, Key, SecretToken };

/** What a program can do with the objects of a kind. */
export type Access = "manage" | "read" | "refer";

/** Something that gives the key of an object: a device of the main entry or of the sync entry. */
export interface KeySource {
  key<K extends KindName>(kind: K, path: string): Key<K>;
}

/** Something that holds the edits: a transaction of the main entry or of the sync entry. */
export type EditTarget = Pick<Edits, "set" | "clear" | "add" | "delete" | "secret">;

/** The parts of an object, such as the members of a pool, by name. */
export type Parts<T extends KindObject> = ReadonlyMap<string, T>;

/** A word that a field can have. A read can also give a word of a later BIG-IP version. */
export type Word<W extends string> = W | (string & {});

/**
 * A value that names an object of one of the kinds: a generated object, its key or its full path. An object or a key of
 * another kind is an `InvalidError`.
 */
export type LinkInput<K extends string = string> = KindObject<K> | Key<K> | string;

/** Values that name objects of the kinds. */
export type LinksInput<K extends string = string> = readonly LinkInput<K>[] | Links<KindObject<K>>;

/** The class of a kind, such as `ltm.Pool`. */
export type KindClass<T extends KindObject = KindObject> =
  (new (observation: ObservedObject) => T) & { readonly KIND: string };

type Form = "text" | "integer" | "flag" | "address" | "endpoint" | "network" | "link" | "links" | "monitors" | "parts"
  | "code" | "structure" | "time" | "secret" | "list";

/** The facts of a field that its form does not give. */
interface FieldFacts {
  /** The kinds that a link can name, or the kind of the parts. */
  readonly to?: readonly string[];
  /** Select only targets of this kind. */
  readonly filter?: string;
  /** The link field of each part, if the parts are links with settings. */
  readonly through?: string;
  /** The words of a field that takes no other value. */
  readonly words?: readonly string[];
  /** The words of true and false. */
  readonly switch?: readonly [on: string, off: string];
  /** The items of a list are integers. */
  readonly items?: "integer";
  /** An edit cannot change it. */
  readonly fixed?: true;
}

type FieldRow = readonly [name: string, id: string, form: Form, facts?: FieldFacts];
type KindRow = readonly [name: string, kind: string, access: Access, fields: readonly FieldRow[]];

const NO_FACTS: FieldFacts = Object.freeze({});

/** For each class: its fields, by property name. */
const fieldsOf = new WeakMap<Function, ReadonlyMap<string, FieldRow>>();
const fieldsIn = (object: object): ReadonlyMap<string, FieldRow> => fieldsOf.get(object.constructor) ?? new Map();

const notRecognised = (object: ObservedObject, id: string, value: string): Error => localError("invalid",
  "bigip.view.not-recognised", `${object.key} ${id}: ${value} does not fit the field`);

/** The error of a field that has no value to read. It names the object, the field and the source. */
function unreadable(object: ObservedObject, id: string): Error {
  const place = placeOf(object);
  const error = place && native().viewCheckField(place.view, place.index, id)[0];
  return error ? makeError(error) : localError("invalid", "bigip.view.not-loaded",
    `${object.key} ${id}: the load did not read it; load it with device.load`);
}

/** The value of a field, or null if it is not set. */
function valueOf(object: ObservedObject, id: string): Value | null {
  const field = object.field(id);
  switch (field.state) {
    case "known": return field.value;
    case "null":
    case "unset": return null;
    default: throw unreadable(object, id);
  }
}

function textOf(value: Value): string {
  if (value.type === "list") return value.text ?? value.items.map(textOf).join(" ");
  return String(value.value);
}

function namesOf(value: Value): readonly string[] {
  if (value.type === "list") return value.items.map(textOf);
  const text = textOf(value);
  return text === "" || text === "none" ? [] : [text];
}

function numberOf(value: Value): number | string | null {
  if (value.type === "integer") return Number.isSafeInteger(Number(value.value)) ? Number(value.value) : null;
  if (value.type === "flag") return Number(value.value);
  const text = textOf(value).trim();
  const number = Number(text);
  return text !== "" && Number.isSafeInteger(number) ? number : text;
}

const TRUE = new Set(["true", "yes", "enabled", "enable"]);

function flagOf(value: Value): boolean {
  if (value.type === "flag") return value.value;
  if (value.type === "integer") return value.value !== 0n;
  return TRUE.has(textOf(value).toLowerCase());
}

/** The value of a field that is no link, as its type in JavaScript. */
function converted(object: ObservedObject, id: string, form: Form, facts: FieldFacts, value: Value): unknown {
  if (facts.switch) return flagOf(value);
  switch (form) {
    case "flag": return flagOf(value);
    case "integer": {
      const number = numberOf(value);
      if (number === null || (typeof number === "string" && !facts.words?.includes(number))) {
        throw notRecognised(object, id, textOf(value));
      }
      return number;
    }
    case "time": {
      const seconds = numberOf(value);
      if (typeof seconds !== "number") throw notRecognised(object, id, textOf(value));
      return new Date(seconds * 1000);
    }
    case "endpoint": return Endpoint.parse(textOf(value));
    case "list": {
      const items = namesOf(value);
      if (facts.items !== "integer") return Object.freeze([...items]);
      const wrong = items.find(item => !/^-?\d+$/.test(item) || !Number.isSafeInteger(Number(item)));
      if (wrong !== undefined) throw notRecognised(object, id, wrong);
      return Object.freeze(items.map(Number));
    }
    default: return textOf(value);
  }
}

/** The object of a key in the view of another object. */
function targetOf(from: ObservedObject, raw: RawKey): KindObject {
  const key = keyFrom(raw);
  const found = placeOf(from)?.find(key);
  if (found === undefined) {
    throw localError("invalid", "bigip.view.not-loaded", `${key}: the load did not read it; load it with device.load`);
  }
  return objectOf(found);
}

function linksOf(object: ObservedObject, id: string, through: string | undefined, kind?: string): readonly RawLink[] {
  const place = placeOf(object);
  if (place === null) throw unreadable(object, id);
  return unwrap(native().viewLinks(place.view, place.index, id, through ?? null, kind ?? null)).entries;
}

const errorIn = (error: NativeError): Error => makeError(error);

/** The object of a link, or a word that BIG-IP takes in its place, or null. */
function followed(object: ObservedObject, id: string): KindObject | string | null {
  const value = valueOf(object, id);
  if (value === null) return null;
  const [link] = linksOf(object, id, undefined);
  if (link === undefined) return namesOf(value)[0] ?? null;
  const [, key, , error] = link;
  if (error !== null) throw errorIn(error);
  return targetOf(object, key as RawKey);
}

let makeLinks: <T extends KindObject>(object: ObservedObject, id: string, through?: string, kind?: string) => Links<T>;

/**
 * The links of one field, in the order of the device. Iteration gives each linked object. A link that leads to no
 * object, because the load did not read it or because it does not exist, throws when the iteration comes to it. Use
 * `names` for the full path of each link, and `settled` for the objects together with the errors.
 */
export class Links<T extends KindObject = KindObject> implements Iterable<T> {
  readonly #object: ObservedObject;
  readonly #id: string;
  readonly #through: string | undefined;
  readonly #entries: readonly RawLink[];

  static { makeLinks = (...link) => new Links(...link); }

  private constructor(object: ObservedObject, id: string, through?: string, kind?: string) {
    this.#object = object;
    this.#id = id;
    this.#through = through;
    this.#entries = linksOf(object, id, through, kind);
    Object.freeze(this);
  }

  #target([, key, , error]: RawLink): T {
    if (error !== null) throw errorIn(error);
    return targetOf(this.#object, key as RawKey) as T;
  }

  /** The number of links. */
  get size(): number { return this.#entries.length; }
  /** The full path of each link, also of an object that the load did not read. */
  get names(): readonly string[] { return Object.freeze(this.#entries.flatMap(([name]) => (name === null ? [] : [name]))); }

  /**
   * The links to the objects of one kind, such as `server.profiles.of(ltm.ProfileClientSsl)`. A link that leads to no
   * object is in the result only if its target can have this kind.
   */
  of<U extends T>(kind: KindClass<U>): Links<U> {
    return makeLinks<U>(this.#object, this.#id, this.#through, kind.KIND);
  }

  *[Symbol.iterator](): Generator<T, void, undefined> {
    for (const entry of this.#entries) yield this.#target(entry);
  }

  /** The result of each link, in the form of `Promise.allSettled`: the object, or why the link leads to none. */
  settled(): PromiseSettledResult<T>[] {
    return this.#entries.map(entry => {
      try {
        return { status: "fulfilled", value: this.#target(entry) };
      } catch (reason) {
        return { status: "rejected", reason };
      }
    });
  }

  /** The full path of each link. */
  toJSON(): readonly string[] { return this.names; }
  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown("Links", () => this.names, depth, options, show);
  }
}

let makeRule: (object: ObservedObject, id: string, value: Value) => MonitorRule;

/** The monitors of a pool, a member or a node, and how many of them must succeed. */
export class MonitorRule<T extends KindObject = KindObject> {
  readonly #text: string;
  /** Each monitor of the rule. */
  readonly monitors: Links<T>;

  static { makeRule = (...rule) => new MonitorRule(...rule); }

  private constructor(object: ObservedObject, id: string, value: Value) {
    this.#text = textOf(value);
    this.monitors = makeLinks<T>(object, id);
    Object.freeze(this);
  }

  /** The rule with its parts: the mode, the minimum and the path of each monitor. */
  get policy(): MonitorPolicy { return MonitorPolicy.parse(this.#text); }
  /** The rule as BIG-IP has it, such as `/Common/http and /Common/tcp`. */
  toString(): string { return this.#text; }
  toJSON(): string { return this.#text; }
  /** @internal */
  [inspect](_: number, options: InspectOptionsStylized): string { return options.stylize(this.#text, "string"); }
}

/** An object that uses another one. */
export interface User {
  /** The object with the link. The user of a certificate is an entry of a profile. */
  readonly object: KindObject;
  /** The catalogue name of the field of the link, such as `cert`. */
  readonly field: string;
  /** The object that has `object` as a part, such as the profile, or `object` itself. */
  readonly owner: KindObject;
}

let usersOf: (object: ObservedObject) => Users;

/** The users of an object in its view. */
export class Users implements Iterable<User> {
  readonly #users: readonly User[];
  /** True if the load read every kind that can use the object. If it is false, there can be more users. */
  readonly complete: boolean;

  static { usersOf = object => new Users(object); }

  private constructor(object: ObservedObject) {
    const place = placeOf(object);
    if (place === null) throw unreadable(object, "used by");
    const { complete, entries } = unwrap(native().viewUsers(place.view, place.index));
    this.complete = complete;
    this.#users = entries.map(([, key, field]) => {
      const user = targetOf(object, key as RawKey);
      let owner = user;
      while (owner.parent !== null) owner = owner.parent;
      return Object.freeze({ object: user, field, owner });
    });
    Object.freeze(this);
  }

  /** The number of links to the object. */
  get size(): number { return this.#users.length; }
  [Symbol.iterator](): Iterator<User> { return this.#users[Symbol.iterator](); }
  /** Each object of one kind that uses the object, itself or through one of its parts. */
  of<T extends KindObject>(kind: KindClass<T>): T[] {
    const found = this.#users.flatMap(({ object, owner }) => [object, owner]);
    return [...new Set(found)].filter(user => user.kind === kind.KIND) as T[];
  }

  toJSON(): unknown {
    return { complete: this.complete, users: this.#users.map(({ object, field }) => ({ ...object.ref.toJSON(), field })) };
  }

  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown("Users", () => this.#users.map(({ object, field }) => mark(`${object} ${field}`)), depth, options, show);
  }
}

/** The code of an error in the place of a value, for `console.log` and `JSON.stringify`. */
class Unreadable {
  readonly #code: string;
  constructor(code: string) { this.#code = code; }
  toJSON(): object { return { error: this.#code }; }
  [inspect](_: number, options: InspectOptionsStylized): string { return options.stylize(`<${this.#code}>`, "special"); }
}

/**
 * The fields of an object, by property name, for a person. It follows no link and it never throws. A field that is not
 * set, that the load did not ask for or that has a secret is not in it.
 */
function valuesOf(object: KindObject): Record<string, unknown> {
  const { observation } = object;
  const values: Record<string, unknown> = {};
  for (const [name, [, id, form, facts = NO_FACTS]] of fieldsIn(object)) {
    if (form === "secret") continue;
    if (form === "parts") {
      const parts = partsOf(observation, facts);
      if (parts.size > 0) values[name] = parts;
      continue;
    }
    const field = observation.fields.get(id);
    // A document gives few of the properties, so the others are not worth a line.
    if (field?.state === "unread" && observation.source !== "declaration") {
      const error = unreadable(observation, id);
      values[name] = new Unreadable(isBigipError(error) ? error.code : "bigip.view.not-loaded");
    }
    if (field?.state !== "known") continue;
    if (form === "links") {
      values[name] = namesOf(field.value);
    } else if (form === "link") {
      if (namesOf(field.value).length > 0) values[name] = textOf(field.value);
    } else {
      try {
        values[name] = converted(observation, id, form, facts, field.value);
      } catch {
        values[name] = textOf(field.value);
      }
    }
  }
  return values;
}

/** The kind of an object, if its class says it. */
type KindOf<T> = T extends KindObject<infer K> ? K : string;

/**
 * An object of one kind in a view. A field gives null when it is not set, and throws when the load or the source did
 * not give it: `NotLoadedError`, or an error that says why. `kind` tells the classes apart in a `switch`.
 */
export class KindObject<K extends string = string> {
  readonly #observation: ObservedObject;
  /** The kind, such as `ltm/pool`. */
  static readonly KIND: string = "";
  /** `manage`, `read` or `refer`. */
  static readonly ACCESS: Access = "refer";

  /** Reads an object of a view. An `InvalidError` for an object of another kind. */
  constructor(observation: ObservedObject) {
    if (!(observation instanceof ObservedObject)) {
      throw argumentError(`${new.target.name} reads an ObservedObject of a view`);
    }
    if (observation.key.kind !== new.target.KIND) {
      throw argumentError(`${new.target.name} reads ${new.target.KIND}, not ${observation.key.kind}`);
    }
    this.#observation = observation;
    Object.freeze(this);
  }

  /** The key of the object of this kind at `path`. No I/O. */
  static keyOf<K extends KindName>(this: { readonly KIND: K }, device: KeySource, path: string): Key<K> {
    return device.key(this.KIND, path);
  }

  /**
   * The object of this kind at a path or of a key, or undefined if the view does not have it. A load of the key of an
   * object that does not exist gives an object with the `presence` `absent` in its `observation`.
   */
  static find<T extends KindObject>(this: KindClass<T>, view: View, at: string | Key<KindOf<T>>): T | undefined {
    if (Key.isKey(at) && at.kind !== this.KIND) throw argumentError(`${this.name} finds ${this.KIND}, not ${at.kind}`);
    const found = view.get(Key.isKey(at) ? at : keyFrom({ kind: this.KIND, name: String(at) }));
    return found && objectOf(found) as T;
  }

  /**
   * Each object of this kind in the view, by its full path. It throws if the device refused the kind, or if it finds
   * none and the load did not read the kind. So an empty map always means that the device has no such object.
   */
  static allIn<T extends KindObject>(this: KindClass<T>, view: View): Map<string, T> {
    const handle = nativeView(view);
    if (handle !== null) unwrap(native().viewCheckKind(handle, this.KIND));
    const found = view.values().filter(({ key }) => key.kind === this.KIND);
    return new Map(found.map(observation => [observation.key.name, objectOf(observation) as T]));
  }

  /** The kind, such as `ltm/pool`. */
  get kind(): K { return this.#observation.key.kind as K; }
  /** The key, for a call that takes one. */
  get ref(): Key<K> { return this.#observation.key as Key<K>; }
  /** The full path, such as `/Common/web`. */
  get name(): string { return this.#observation.key.name; }
  /** The object that has this part, or null. */
  get parent(): KindObject | null {
    const parent = placeOf(this.#observation)?.parent;
    return parent ? objectOf(parent) : null;
  }
  /** Each object of the view that links to this one. */
  get usedBy(): Users { return usersOf(this.#observation); }
  /** What the source gave for the object: each field with its state. */
  get observation(): ObservedObject { return this.#observation; }
  /** The state of a field by its catalogue name, such as `default-pool`. */
  fieldState(field: string): Field { return this.#observation.field(field); }
  toString(): string { return `${this.constructor.name} ${this.name}`; }
  /** The kind, the name and each field that has a value. A link is the path of its object. */
  toJSON(): Record<string, unknown> {
    return { kind: this.kind, name: this.name, ...plainOf(valuesOf(this)) as object };
  }
  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown(String(this), () => valuesOf(this), depth, options, show);
  }
}

/** The object of a key in a view that has it. */
export const objectAt = (view: View, key: Key): KindObject => objectOf(view.get(key) as ObservedObject);

const objects = new WeakMap<ObservedObject, KindObject>();

/** The object of an observation. The same observation always gives the same object. */
function objectOf(observation: ObservedObject): KindObject {
  let object = objects.get(observation);
  if (object === undefined) {
    object = new (classOf(observation.key.kind))(observation);
    objects.set(observation, object);
  }
  return object;
}

/** The object of a view with a path and one of the kinds. `ltm/monitor/*` is a family, and no kinds are each kind. */
export function objectIn(view: View, kinds: readonly string[], path: string): KindObject {
  const has = (kind: string): boolean => kinds.length === 0
    || kinds.some(one => (one.endsWith("*") ? kind.startsWith(one.slice(0, -1)) : kind === one));
  const found = view.values().find(({ key, presence }) => key.name === path && presence !== "absent" && has(key.kind));
  if (found) return objectOf(found);
  const handle = nativeView(view);
  const single = kinds.filter(kind => !kind.endsWith("*"));
  if (handle !== null) for (const kind of single) unwrap(native().viewCheckKind(handle, kind));
  if (single.length === 0 || single.length < kinds.length) {
    throw localError("invalid", "bigip.view.not-loaded", `${path}: the load did not read it; load it with device.load`);
  }
  throw localError("not-found", "bigip.view.no-object", `${path}: the device does not have it`);
}

function partsOf(object: ObservedObject, { to = [] }: FieldFacts): Parts<KindObject> {
  const parts = [...object.parts.values()].filter(({ key }) => key.kind === to[0]);
  return new FixedMap(parts.map(part => [part.key.name, objectOf(part)]));
}

/** Throws if the source did not give every part, so that an empty map always means that there is no part. */
function checkParts(object: ObservedObject, id: string, { to: [part] = [] }: FieldFacts): void {
  const place = placeOf(object);
  if (place !== null && part !== undefined) unwrap(native().viewCheckParts(place.view, place.index, id, part));
  else if (object.fields.get(id)?.state === "unread") throw unreadable(object, id);
}

function partsIn(object: ObservedObject, id: string, facts: FieldFacts): Parts<KindObject> {
  checkParts(object, id, facts);
  return partsOf(object, facts);
}

/** The path that a value names, after a check of its kind. */
function linkText(value: unknown, id: string, to: readonly string[]): string {
  if (value instanceof KindObject || Key.isKey(value)) {
    if (to.length > 0 && !to.includes(value.kind)) {
      const kinds = to.length > 3 ? `one of ${to.length} kinds` : to.join(" or ");
      throw argumentError(`${id} takes ${kinds}, not ${value.kind}`);
    }
    return value.name;
  }
  if (typeof value !== "string") throw argumentError(`${id} takes an object, its key or its path`);
  return value;
}

/** The value that a transaction takes for a field. */
function inputOf([name, id, form, facts = NO_FACTS]: FieldRow, value: unknown): FieldInput | SecretToken {
  const refuse = (what: string): never => { throw argumentError(`${name} takes ${what}`); };
  if (value === null) refuse("no null: clear the field");
  if (facts.switch) {
    if (typeof value !== "boolean") return refuse("true or false");
    return facts.switch[value ? 0 : 1];
  }
  switch (form) {
    case "secret": return value instanceof SecretToken ? value : refuse("a SecretToken");
    case "flag": return typeof value === "boolean" ? value : refuse("true or false");
    case "integer":
      if (typeof value === "bigint" || Number.isSafeInteger(value)) return value as bigint | number;
      if (typeof value === "string" && facts.words?.includes(value)) return value;
      return refuse(["an integer", ...facts.words ?? []].join(" or "));
    case "time": return value instanceof Date ? Math.trunc(value.getTime() / 1000) : refuse("a Date");
    case "link": return linkText(value, name, facts.to ?? []);
    case "links": {
      const items: readonly unknown[] = value instanceof Links ? value.names
        : Array.isArray(value) ? value : refuse("an array");
      return items.map(item => linkText(item, name, facts.to ?? []));
    }
    case "list":
      if (facts.items === "integer") {
        return Array.isArray(value) && value.every(Number.isSafeInteger) ? value : refuse("an array of integers");
      }
      if (!Array.isArray(value) || !value.every(item => typeof item === "string")) return refuse("an array of strings");
      if (facts.words && !value.every(item => facts.words?.includes(item))) return refuse(`words of ${facts.words.join(", ")}`);
      return value;
    case "monitors":
    case "endpoint":
      return typeof value === "string" || value instanceof Endpoint || value instanceof MonitorRule ? String(value)
        : refuse("a string");
    default:
      if (typeof value !== "string") return refuse("a string");
      if (facts.words && !facts.words.includes(value)) return refuse(facts.words.join(" or "));
      return value;
  }
}

/** The transaction, the key of the object, the path in it, and the key of the object or part itself. */
interface Edited {
  readonly tx: EditTarget;
  readonly key: Key;
  readonly path: readonly string[];
  readonly ref: Key;
}

let editedBy: (edit: KindEdit<string, object, string>) => Edited;

/**
 * The changes to one object, held in a transaction. No method does I/O. An edit holds only changes: read a field from
 * the view.
 */
export class KindEdit<K extends string = string, F extends object = object, C extends string = string> {
  readonly #edited: Edited;
  /** The kind, such as `ltm/pool`. */
  static readonly KIND: string = "";

  static { editedBy = edit => edit.#edited; }

  constructor(tx: EditTarget, key: Key<K>);
  /** @internal */
  constructor(tx: EditTarget, key: Key, path: readonly string[], ref: Key);
  /** Edits the object of a key, of the kind of the class. */
  constructor(tx: EditTarget, key: Key, path: readonly string[] = [], ref: Key = key) {
    if (!Key.isKey(key)) throw argumentError("expected a Key from device.key(kind, path)");
    if (ref.kind !== new.target.KIND) throw argumentError(`${new.target.name} edits ${new.target.KIND}, not ${ref.kind}`);
    this.#edited = Object.freeze({ tx, key, path: Object.freeze([...path]), ref });
    Object.freeze(this);
  }

  /** The key of the object or of the part. */
  get ref(): Key<K> { return this.#edited.ref as Key<K>; }

  /** Sets fields, and leaves the others as they are. A field with the value `undefined` is not set. */
  set(fields: F): this {
    const { tx, key, path } = this.#edited;
    const given = inputs(this, fields);
    for (const { id, value } of given.values) {
      if (value instanceof SecretToken) tx.secret(key, [...path, id], value);
      else tx.set(key, [...path, id], value);
    }
    for (const [parts, name, part] of given.parts) parts.get(name).set(part);
    return this;
  }

  /** Clears fields, so that each has its default value. */
  clear(...fields: C[]): this {
    const { tx, key, path } = this.#edited;
    for (const [, id] of fields.map(name => editable(this, name))) tx.clear(key, [...path, id]);
    return this;
  }

  toString(): string { return `${this.constructor.name} ${this.ref.name}`; }

  /** @internal Creates the object with fields. The generated types give this method to each kind that is no part. */
  static add(tx: EditTarget, key: Key, fields: object = {}): KindEdit {
    const edit = new this(tx, key);
    addTo(tx, edit, fields);
    return edit;
  }
}

/** The row of a field that an edit can change. */
function editable(edit: KindEdit<string, object, string>, name: string): FieldRow {
  const row = fieldsIn(edit).get(name);
  if (row === undefined) throw argumentError(`${edit.constructor.name} has no field ${name}`);
  return row;
}

type PartInput = readonly [parts: PartsEdit<KindEdit, object>, name: string, fields: object];

/** The input of each field, and the fields of each part. It checks all of them before the first edit. */
function inputs(edit: KindEdit<string, object, string>, fields: object): {
  readonly values: { id: string; value: FieldInput | SecretToken }[]; readonly parts: PartInput[];
} {
  if (typeof fields !== "object" || fields === null) throw argumentError("the fields of an edit are an object");
  const values: { id: string; value: FieldInput | SecretToken }[] = [];
  const parts: PartInput[] = [];
  for (const [name, value] of Object.entries(fields)) {
    const row = editable(edit, name);
    if (value === undefined) continue;
    if (row[2] !== "parts") {
      values.push({ id: row[1], value: inputOf(row, value) });
      continue;
    }
    if (typeof value !== "object" || value === null) throw argumentError(`${name} takes an object with the parts by name`);
    const editOf = (edit as unknown as Record<string, PartsEdit<KindEdit, object>>)[name] as PartsEdit<KindEdit, object>;
    for (const [part, given] of value instanceof Map ? value : Object.entries(value)) {
      inputs(editOf.get(part), given);
      parts.push([editOf, part, given]);
    }
  }
  return { values, parts };
}

function addTo(tx: EditTarget, edit: KindEdit<string, object, string>, fields: object): void {
  const { ref } = editedBy(edit);
  const given = inputs(edit, fields);
  const isSecret = (value: unknown) => value instanceof SecretToken;
  tx.add(ref, Object.fromEntries(given.values.filter(({ value }) => !isSecret(value))
    .map(({ id, value }) => [id, value as FieldInput])));
  for (const { id, value } of given.values) if (value instanceof SecretToken) tx.secret(ref, [id], value);
  for (const [parts, name, part] of given.parts) parts.add(name, part);
}

let partsEditOf: (owner: KindEdit, id: string, kind: string) => PartsEdit<KindEdit, object>;

/** The parts of an edited object, by name. */
export class PartsEdit<E extends KindEdit<string, any, any>, F extends object = object> {
  readonly #owner: KindEdit;
  readonly #id: string;
  readonly #kind: string;

  static { partsEditOf = (...parts) => new PartsEdit(...parts); }

  private constructor(owner: KindEdit, id: string, kind: string) {
    this.#owner = owner;
    this.#id = id;
    this.#kind = kind;
    Object.freeze(this);
  }

  /** The edit of one part, such as a member of a pool. */
  get(name: LinkInput): E {
    const { tx, key, path, ref } = editedBy(this.#owner);
    const text = linkText(name, this.#id, []);
    const Part = classOf(this.#kind, true);
    return new Part(tx, key, [...path, this.#id, text], ref.part(this.#kind as `${string}/${string}`, text)) as unknown as E;
  }

  /** Adds a part with fields, and leaves the others as they are. */
  add(name: LinkInput, fields?: F): E {
    const edit = this.get(name);
    addTo(editedBy(edit).tx, edit, fields ?? {});
    return edit;
  }

  /** Deletes a part, and leaves the others as they are. */
  delete(name: LinkInput): void {
    const { tx, ref } = editedBy(this.get(name));
    tx.delete(ref);
  }
}

type EditClass = { new (tx: EditTarget, key: Key, path: readonly string[], ref: Key): KindEdit; readonly KIND: string };

interface Built { readonly read: KindClass; readonly edit: EditClass | null }

const built = new Map<string, Built>();
const requireModule = createRequire(import.meta.url);

/**
 * The class of a kind, which can be in a module that the program did not import. Then this loads the module: a static
 * import of each linked module would load nearly the full model.
 */
function classOf(kind: string): KindClass;
function classOf(kind: string, edit: true): EditClass;
function classOf(kind: string, edit = false): KindClass | EditClass {
  if (!built.has(kind)) {
    const module = kind.split("/", 1)[0] as keyof typeof MODULES;
    if (Object.hasOwn(MODULES, module)) requireModule(`./${MODULES[module]}.mjs`);
  }
  const found = edit ? built.get(kind)?.edit : built.get(kind)?.read;
  if (!found) throw localError("unsupported", "bigip.view.kind", `the catalogue has no class for ${kind}`);
  return found;
}

function named<T extends Function>(value: T, name: string): T {
  Object.defineProperty(value, "name", { value: name });
  return value;
}

function constant(target: Function, name: string, value: string): void {
  Object.defineProperty(target, name, { value, enumerable: true });
}

function getter(target: { readonly prototype: object }, name: string, get: (this: never) => unknown): void {
  Object.defineProperty(target.prototype, name, { get, configurable: true });
}

/** The getters of one field of a read class. */
function readers(Read: KindClass, name: string, id: string, form: Form, facts: FieldFacts): void {
  switch (form) {
    case "parts": {
      const parts = function (this: KindObject) { return partsIn(this.observation, id, facts); };
      if (facts.through === undefined) return getter(Read, name, parts);
      getter(Read, name, function (this: KindObject) {
        checkParts(this.observation, id, facts);
        return makeLinks(this.observation, id, facts.through);
      });
      return;
    }
    case "links":
      return getter(Read, name, function (this: KindObject) {
        return makeLinks(this.observation, id, undefined, facts.filter);
      });
    case "link":
      getter(Read, name, function (this: KindObject) { return followed(this.observation, id); });
      return getter(Read, `${name}Name`, function (this: KindObject) {
        const value = valueOf(this.observation, id);
        return value && textOf(value);
      });
    case "monitors":
      return getter(Read, name, function (this: KindObject) {
        const value = valueOf(this.observation, id);
        return value && makeRule(this.observation, id, value);
      });
    default:
      getter(Read, name, function (this: KindObject) {
        const value = valueOf(this.observation, id);
        return value && converted(this.observation, id, form, facts, value);
      });
  }
}

/** `links` of a kind with links that have settings: the entries of each such field. */
function entriesOf(Read: KindClass, rows: readonly FieldRow[]): void {
  const through = rows.filter(([, , , facts]) => facts?.through !== undefined);
  if (through.length === 0) return;
  getter(Read, "links", function (this: KindObject) {
    return Object.freeze(Object.fromEntries(through.map(([name, id, , facts]) =>
      [name, partsIn(this.observation, id, facts ?? NO_FACTS)])));
  });
}

/** Whether the key belongs to the certificate: `matches` of `sys.FileSslCert`. */
function matches(this: KindObject, key: KindObject): boolean {
  if (!(key instanceof KindObject) || key.kind !== "sys/file/ssl-key") throw argumentError("matches takes a FileSslKey");
  const [certificate, other] = [placeOf(this.observation), placeOf(key.observation)];
  if (certificate === null) throw unreadable(this.observation, "public-key");
  if (other === null) throw unreadable(key.observation, "public-key");
  return unwrap(native().viewIsPair(certificate.view, certificate.index, other.view, other.index));
}

/** The members of `sys.Db` that give the value in its own type. */
function variableOf(Read: KindClass): void {
  const place = (object: KindObject, id: string): Place => {
    const found = placeOf(object.observation);
    if (found === null) throw unreadable(object.observation, id);
    return found;
  };
  getter(Read, "typedValue", function (this: KindObject) { return variableValue(place(this, "value"), false); });
  getter(Read, "typedDefault", function (this: KindObject) { return variableValue(place(this, "default-value"), true); });
  getter(Read, "permits", function (this: KindObject) { return variableRange(place(this, "value-range")); });
}

/** Builds the classes of one kind: the read class, and the edit class of a kind that the library can manage. */
function buildKind([name, kind, access, rows]: KindRow): [string, unknown][] {
  const Read = named(class extends KindObject {}, name);
  constant(Read, "KIND", kind);
  constant(Read, "ACCESS", access);
  fieldsOf.set(Read, new Map(rows.map(row => [row[0], row])));
  for (const [field, id, form, facts = NO_FACTS] of rows) readers(Read, field, id, form, facts);
  entriesOf(Read, rows);
  if (kind === "sys/file/ssl-cert") Object.defineProperty(Read.prototype, "matches", { value: matches });
  if (kind === "sys/db") variableOf(Read);
  if (access !== "manage") {
    built.set(kind, { read: Read, edit: null });
    return [[name, Read]];
  }
  const Edit = named(class extends KindEdit {}, `${name}Edit`);
  constant(Edit, "KIND", kind);
  const editableRows = rows.filter(([, , , facts]) => facts?.fixed !== true);
  fieldsOf.set(Edit, new Map(editableRows.map(row => [row[0], row])));
  for (const [field, id, form, facts] of editableRows) {
    if (form !== "parts") continue;
    getter(Edit, field, function (this: KindEdit) { return partsEditOf(this, id, facts?.to?.[0] ?? ""); });
  }
  built.set(kind, { read: Read, edit: Edit as unknown as EditClass });
  return [[name, Read], [`${name}Edit`, Edit]];
}

/** Builds the classes of one module of the catalogue, by name, from its table. */
export function define(kinds: readonly KindRow[]): Readonly<Record<string, any>> {
  return Object.freeze(Object.fromEntries(kinds.flatMap(buildKind)));
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The base of the generated classes of the model.
//
// `bigip-control-generate js` writes one module for each module of the catalogue, such as `bigip-control/model/ltm`.
// Each kind has a class that reads a loaded `ObservedObject`, and each kind that the library can manage also has an
// edit class that changes it through a `Transaction`. Each field is a getter on the prototype, and each object is
// frozen: there are no proxies and no dynamic properties.

import type { InspectOptionsStylized } from "node:util";
import { native, unwrap } from "../adaptor/call.mjs";
import { argumentError, makeError } from "../adaptor/errors.mjs";
import type { AnyBigipError } from "../adaptor/errors.mjs";
import { Key } from "../adaptor/key.mjs";
import type { Edits, FieldInput } from "../adaptor/transaction.mjs";
import { ObservedObject } from "../adaptor/view.mjs";
import type { Field, Value, View } from "../adaptor/view.mjs";
import { FixedMap, inspect, plainOf, shown } from "../internal.mjs";
import type { Inspect } from "../internal.mjs";

/** What a program can do with the objects of a kind. */
export type Access = "manage" | "read" | "refer";

/** Something that gives the key of an object: a device of the main entry or of the sync entry. */
export interface KeySource {
  key(kind: string, path: string): Key;
}

/** Something that holds the edits: a transaction of the main entry or of the sync entry. */
export type EditTarget = Pick<Edits, "set" | "clear">;

/** The parts of an object, such as the members of a pool, by name. */
export type Parts<T extends KindObject> = ReadonlyMap<string, T>;

/** A field of a list of links, such as the rules of a virtual server. */
export type Links = readonly string[];

/**
 * A value that names an object: a generated object, its key or its full path. An object or a key of a kind that the
 * field cannot name is a `TypeError`.
 */
export type LinkInput = KindObject | Key | string;

/** One field of a kind, as the compiled catalogue gives it. */
interface CatalogueField {
  readonly name: string;
  readonly id: string;
  readonly form: string;
  readonly part: CataloguePart;
  readonly editable: boolean;
  readonly clear: string;
  readonly to: readonly string[];
}

interface CataloguePart { readonly module: string; readonly class: string; readonly kind: string; readonly access: Access }

interface CatalogueKind {
  readonly class: string;
  readonly kind: string;
  readonly access: Access;
  readonly fields: readonly CatalogueField[];
}

interface CatalogueModule { readonly digest: string; readonly kinds: readonly CatalogueKind[] }

function notLoaded(kind: string, field: string, why: string): AnyBigipError {
  return makeError({
    kind: "error", class: "invalid", code: "bigip.view.not-loaded",
    message: `${kind} ${field}: ${why}; load it with device.load`, retry: "refresh", delivery: "not-sent",
  });
}

function text(value: Value): string {
  if (value.type === "list") return value.text ?? value.items.map(textOfItem).join(" ");
  return String(value.value);
}

const textOfItem = (item: Value): string => (item.type === "list" ? text(item) : String(item.value));

function integer(value: Value): bigint {
  if (value.type === "integer") return value.value;
  if (value.type === "flag") return value.value ? 1n : 0n;
  return BigInt(text(value));
}

const TRUE = new Set(["true", "yes", "enabled", "enable"]);

const flag = (value: Value): boolean => (value.type === "flag" ? value.value : TRUE.has(text(value).toLowerCase()));

function names(value: Value): Links {
  if (value.type === "list") return Object.freeze(value.items.map(textOfItem));
  const found = text(value);
  return Object.freeze(found === "" || found === "none" ? [] : [found]);
}

/** The conversion of each form that is not text. */
const READ: Readonly<Record<string, (value: Value) => unknown>> = { integer, flag, links: names };

/** For each class: the name, the catalogue name and the form of each field. */
const fieldsOf = new WeakMap<Function, readonly CatalogueField[]>();

/** The fields of an object that have a value, by property name. A field that has none to read is not in it. */
function valuesOf(object: KindObject): Record<string, unknown> {
  const names = fieldsOf.get(object.constructor) ?? [];
  return Object.fromEntries(names
    .filter(({ id, form }) => form === "parts" || ["known", "null", "unset"].includes(object.fieldState(id).state))
    .map(({ name }) => [name, (object as unknown as Record<string, unknown>)[name]])
    .filter(([, value]) => value !== null && !(value instanceof Map && value.size === 0)));
}

/**
 * An object of one kind, read from an observation of a view. A field gives null when it is not set or is null, and
 * throws `NotLoadedError` when the load did not read it.
 */
export class KindObject {
  readonly #observation: ObservedObject;
  /** The kind, such as `ltm/pool`. */
  static readonly KIND: string = "";
  /** `manage`, `read` or `refer`. */
  static readonly ACCESS: Access = "refer";

  /** Reads an observation of the kind of the class. A `TypeError` for an observation of another kind. */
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
  static keyOf(device: KeySource, path: string): Key { return device.key(this.KIND, path); }

  /** Each object of this kind in the view, by its full path. */
  static allIn<T extends KindObject>(
    this: (new (observation: ObservedObject) => T) & { readonly KIND: string }, view: View,
  ): Map<string, T> {
    const found = new Map<string, T>();
    for (const observation of view) {
      if (observation.key.kind === this.KIND) found.set(observation.key.name, new this(observation));
    }
    return found;
  }

  /** The key. */
  get key(): Key { return this.#observation.key; }
  /** The full path, such as `/Common/web`. */
  get name(): string { return this.#observation.key.name; }
  /** The observation that the object reads. */
  get observation(): ObservedObject { return this.#observation; }
  /** The state of a field by its catalogue name, such as `default-pool`. */
  fieldState(field: string): Field { return this.#observation.field(field); }
  toString(): string { return `${this.constructor.name} ${this.name}`; }
  /** The path and each field that has a value, by property name, with each `bigint` as text. */
  toJSON(): Record<string, unknown> { return { name: this.name, ...plainOf(valuesOf(this)) as object }; }
  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown(String(this), () => valuesOf(this), depth, options, show);
  }
}

const kindOf = (object: KindObject): string => (object.constructor as typeof KindObject).KIND;

function readField(object: KindObject, id: string, convert: (value: Value) => unknown): unknown {
  const state = object.fieldState(id);
  switch (state.state) {
    case "known": return convert(state.value);
    case "null":
    case "unset": return null;
    case "unread": throw notLoaded(kindOf(object), id, "the load did not read it");
    default: throw notLoaded(kindOf(object), id, "its value is opaque");
  }
}

function readParts(object: KindObject, part: CataloguePart): Parts<KindObject> {
  const Part = classOf(part) as typeof KindObject;
  const found: [string, KindObject][] = [];
  for (const [name, observation] of object.observation.parts) {
    if (observation.key.kind === Part.KIND) found.push([name, new Part(observation)]);
  }
  return new FixedMap(found);
}

/** The value that a transaction takes. An object must have a kind that the field can name. */
function plain(value: unknown, id: string, to: readonly string[]): FieldInput {
  if (value instanceof KindObject || Key.isKey(value)) {
    const kind = value instanceof KindObject ? value.key.kind : value.kind;
    if (to.length > 0 && !to.includes(kind)) throw argumentError(`${id} takes ${to.join(" or ")}, not ${kind}`);
    return value.name;
  }
  if (Array.isArray(value)) return value.map(item => plain(item, id, to)) as FieldInput;
  if (["string", "number", "bigint", "boolean"].includes(typeof value)) return value as FieldInput;
  // An endpoint gives its BIG-IP text.
  return String(value);
}

/** The transaction, the key and the path of an edit. */
interface Edited { readonly tx: EditTarget; readonly key: Key; readonly path: readonly string[] }

let editedBy: (edit: KindEdit) => Edited;

/**
 * The changes to one object, held in a transaction. Set a field to set it, and call its `clear` method to clear it. An
 * edit holds only changes: read a field from the view.
 */
export class KindEdit {
  readonly #edited: Edited;
  /** The kind, such as `ltm/pool`. */
  static readonly KIND: string = "";

  static { editedBy = edit => edit.#edited; }

  constructor(tx: EditTarget, key: Key);
  /** @internal */
  constructor(tx: EditTarget, key: Key, path?: readonly string[]);
  /** Edits the object of a key, of the kind of the class. */
  constructor(tx: EditTarget, key: Key, path: readonly string[] = []) {
    if (!Key.isKey(key)) throw argumentError("expected a Key from device.key(kind, path)");
    if (path.length === 0 && key.kind !== new.target.KIND) {
      throw argumentError(`${new.target.name} edits ${new.target.KIND}, not ${key.kind}`);
    }
    this.#edited = { tx, key, path: Object.freeze([...path]) };
    Object.freeze(this);
  }

  /** The key of the object. */
  get key(): Key { return this.#edited.key; }
  toString(): string { return `${this.constructor.name} ${this.key.name}`; }
}

function setField(edit: KindEdit, id: string, to: readonly string[], value: unknown): void {
  if (value === null || value === undefined) {
    throw argumentError(`null cannot set ${id}: call the clear method of the field`);
  }
  const { tx, key, path } = editedBy(edit);
  tx.set(key, [...path, id], plain(value, id, to));
}

function clearField(edit: KindEdit, id: string): void {
  const { tx, key, path } = editedBy(edit);
  tx.clear(key, [...path, id]);
}

let partsEditOf: (owner: KindEdit, id: string, part: CataloguePart) => PartsEdit<KindEdit>;

/** The parts of an edited object, by name. */
export class PartsEdit<E extends KindEdit> {
  readonly #owner: KindEdit;
  readonly #id: string;
  readonly #part: CataloguePart;

  static { partsEditOf = (...parts) => new PartsEdit(...parts); }

  private constructor(owner: KindEdit, id: string, part: CataloguePart) {
    this.#owner = owner;
    this.#id = id;
    this.#part = part;
    Object.freeze(this);
  }

  /** The edit of one part, such as a member of a pool. */
  get(name: string): E {
    const { tx, key, path } = editedBy(this.#owner);
    const Part = classOf(this.#part, "Edit") as typeof KindEdit;
    return new Part(tx, key, [...path, this.#id, String(name)]) as E;
  }
}

type Classes = Readonly<Record<string, typeof KindObject | typeof KindEdit>>;

const built = new Map<string, Classes>();

/** The class of a part kind, which can be in another module. */
function classOf(part: CataloguePart, suffix = ""): typeof KindObject | typeof KindEdit {
  const found = classesOf(part.module)[`${part.class}${suffix}`];
  if (found === undefined) throw argumentError(`the catalogue has no class ${part.class}${suffix} for ${part.kind}`);
  return found;
}

const interfaceOf = (module: string): CatalogueModule => JSON.parse(unwrap(native().interfaceModule(module)));

function named<T extends Function>(value: T, name: string): T {
  Object.defineProperty(value, "name", { value: name });
  return value;
}

function constant(target: Function, name: string, value: string): void {
  Object.defineProperty(target, name, { value, enumerable: true });
}

/** Builds the classes of one kind: the read class, and the edit class of a kind that the library can manage. */
function buildKind(kind: CatalogueKind): [string, typeof KindObject | typeof KindEdit][] {
  const Read = named(class extends KindObject {}, kind.class);
  constant(Read, "KIND", kind.kind);
  constant(Read, "ACCESS", kind.access);
  fieldsOf.set(Read, kind.fields);
  const Edit = named(class extends KindEdit {}, `${kind.class}Edit`);
  constant(Edit, "KIND", kind.kind);
  for (const { name, id, form, part, editable, clear, to } of kind.fields) {
    if (form === "parts") {
      Object.defineProperty(Read.prototype, name, { get(this: KindObject) { return readParts(this, part); } });
      if (editable && part.access === "manage") {
        Object.defineProperty(Edit.prototype, name, { get(this: KindEdit) { return partsEditOf(this, id, part); } });
      }
      continue;
    }
    const convert = READ[form] ?? text;
    Object.defineProperty(Read.prototype, name, { get(this: KindObject) { return readField(this, id, convert); } });
    if (editable) {
      Object.defineProperty(Edit.prototype, name, {
        get() { throw argumentError(`${id}: an edit holds only changes; read the field from the view`); },
        set(this: KindEdit, value: unknown) { setField(this, id, to, value); },
      });
      Object.defineProperty(Edit.prototype, clear, {
        value: named(function (this: KindEdit) { clearField(this, id); }, clear),
      });
    }
  }
  return kind.access === "manage" ? [[kind.class, Read], [`${kind.class}Edit`, Edit]] : [[kind.class, Read]];
}

/**
 * The classes of one module of the catalogue, such as `ltm`, by name. The first call builds them from the compiled
 * catalogue of the native module, and each later call gives the same classes.
 */
export function classesOf(module: string): Classes {
  let classes = built.get(module);
  if (classes === undefined) {
    classes = Object.freeze(Object.fromEntries(interfaceOf(module).kinds.flatMap(buildKind)));
    built.set(module, classes);
  }
  return classes;
}

/** The digest of the compiled catalogue of the native module, as `sha256:` and hex. */
export const interfaceDigest = (module: string): string => interfaceOf(module).digest;

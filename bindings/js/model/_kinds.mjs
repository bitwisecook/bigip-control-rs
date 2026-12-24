// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The base of the generated classes of the model. The package does not export this module.
//
// `bigip-control-generate js` writes one module for each module of the catalogue, such as `bigip-control/model/ltm`.
// Each kind has a class that reads a loaded `ObservedObject`, and each kind that the library can manage also has an
// edit class that changes it through a `Transaction`:
//
//   import { Pool, PoolEdit } from "bigip-control/model/ltm";
//
//   const pool = new Pool(view.get(device.key("ltm/pool", "/Common/web")));
//   pool.loadBalancingMode;                   // a string, or null when it is not set
//
//   const edit = new PoolEdit(tx, pool.key);
//   edit.description = "checkout";
//   edit.members.get("/Common/web1:80").ratio = 5;
//   edit.clearDescription();
//
// A field gives null when it is not set or is null. A field that the load did not read throws `NotLoadedError`, so an
// absent value never looks empty. Each field is a getter on the prototype, and each object is frozen: there are no
// proxies and no dynamic properties.

import { nativeAdaptor } from "../adaptor/native.mjs";
import { inspect, plainOf, shownAs } from "../internal.mjs";
import { argumentError, makeError } from "../adaptor/errors.mjs";
import { Key } from "../adaptor/key.mjs";
import { ObservedObject } from "../adaptor/view.mjs";

function notLoaded(kind, field, why) {
  return makeError({
    kind: "error", class: "invalid", code: "bigip.view.not-loaded",
    message: `${kind} ${field}: ${why}; load it with device.load`, retry: "refresh", delivery: "not-sent",
  });
}

// Conversions from a value of an observation to the native type of a form.

function text(value) {
  if (value.type === "list") return value.text ?? value.items.map(item => String(item.value)).join(" ");
  return String(value.value);
}

function integer(value) {
  if (value.type === "integer") return value.value;
  if (value.type === "flag") return value.value ? 1n : 0n;
  return BigInt(text(value));
}

const TRUE = new Set(["true", "yes", "enabled", "enable"]);

function flag(value) {
  return value.type === "flag" ? value.value : TRUE.has(text(value).toLowerCase());
}

function names(value) {
  if (value.type === "list") return Object.freeze(value.items.map(item => String(item.value)));
  const found = text(value);
  return Object.freeze(found === "" || found === "none" ? [] : [found]);
}

/** The conversion of each form that is not text. */
const READ = { integer, flag, links: names };

const sealed = new WeakSet();

/** A map that cannot change, for the parts of an object. */
class Parts extends Map {
  constructor(entries) {
    super(entries);
    sealed.add(this);
    Object.freeze(this);
  }

  set(key, value) {
    if (sealed.has(this)) throw argumentError("the parts of a view cannot change");
    return super.set(key, value);
  }

  delete() { throw argumentError("the parts of a view cannot change"); }
  clear() { throw argumentError("the parts of a view cannot change"); }
}

const observations = new WeakMap();

/** For each class: the name, the catalogue name and the form of each field. */
const fieldsOf = new WeakMap();

/** The fields of an object that have a value, by property name. A field that has none to read is not in it. */
function valuesOf(object) {
  const observation = observations.get(object);
  const names = fieldsOf.get(object.constructor) ?? [];
  return Object.fromEntries(names
    .filter(({ id, form }) => form === "parts" || ["known", "null", "unset"].includes(observation.field(id).state))
    .map(({ name }) => [name, object[name]])
    .filter(([, value]) => value !== null && !(value instanceof Parts && value.size === 0)));
}

const showKind = shownAs(String, valuesOf);

/** An object of one kind, read from an observation of a view. */
export class KindObject {
  /** The kind, such as `ltm/pool`. */
  static KIND = "";
  /** `manage`, `read` or `refer`. */
  static ACCESS = "refer";

  constructor(observation) {
    if (!(observation instanceof ObservedObject)) {
      throw argumentError(`${new.target.name} reads an ObservedObject of a view`);
    }
    if (observation.key.kind !== new.target.KIND) {
      throw argumentError(`${new.target.name} reads ${new.target.KIND}, not ${observation.key.kind}`);
    }
    observations.set(this, observation);
    Object.freeze(this);
  }

  /** The key of the object of this kind at `path`. No I/O. */
  static keyOf(device, path) { return device.key(this.KIND, path); }

  /** Each object of this kind in the view, by its full path. */
  static allIn(view) {
    const found = new Map();
    for (const observation of view) {
      if (observation.key.kind === this.KIND) found.set(observation.key.name, new this(observation));
    }
    return found;
  }

  /** The key. */
  get key() { return observations.get(this).key; }
  /** The full path, such as `/Common/web`. */
  get name() { return observations.get(this).key.name; }
  /** The observation that the object reads. */
  get observation() { return observations.get(this); }
  /** The state of a field by its catalogue name, such as `default-pool`. */
  fieldState(field) { return observations.get(this).field(field); }
  toString() { return `${this.constructor.name} ${this.name}`; }
  /** The path and each field that has a value, by property name, with each `bigint` as text. */
  toJSON() { return { name: this.name, ...plainOf(valuesOf(this)) }; }
  /** `console.log` shows each field that has a value. */
  [inspect](...args) { return showKind.apply(this, args); }
}

function readField(object, id, convert) {
  const state = observations.get(object).field(id);
  switch (state.state) {
    case "known": return convert(state.value);
    case "null":
    case "unset": return null;
    case "unread": throw notLoaded(object.constructor.KIND, id, "the load did not read it");
    default: throw notLoaded(object.constructor.KIND, id, "its value is opaque");
  }
}

function readParts(object, id, part) {
  const Part = classOf(part);
  const found = [];
  for (const [name, observation] of observations.get(object).parts) {
    if (observation.key.kind === Part.KIND) found.push([name, new Part(observation)]);
  }
  return new Parts(found);
}

// Edits.

const edits = new WeakMap();

/** The value that a transaction takes. An object must have a kind that the field can name. */
function plain(value, id, to) {
  if (value instanceof KindObject || Key.isKey(value)) {
    const kind = value instanceof KindObject ? value.key.kind : value.kind;
    if (to.length > 0 && !to.includes(kind)) throw argumentError(`${id} takes ${to.join(" or ")}, not ${kind}`);
    return value.name;
  }
  if (Array.isArray(value)) return value.map(item => plain(item, id, to));
  if (["string", "number", "bigint", "boolean"].includes(typeof value)) return value;
  // An endpoint gives its BIG-IP text.
  return String(value);
}

/** The changes to one object, held in a transaction. */
export class KindEdit {
  /** The kind, such as `ltm/pool`. */
  static KIND = "";

  constructor(tx, key, path = []) {
    if (!Key.isKey(key)) throw argumentError("expected a Key from device.key(kind, path)");
    if (path.length === 0 && key.kind !== new.target.KIND) {
      throw argumentError(`${new.target.name} edits ${new.target.KIND}, not ${key.kind}`);
    }
    edits.set(this, { tx, key, path: Object.freeze([...path]) });
    Object.freeze(this);
  }

  /** The key of the object. */
  get key() { return edits.get(this).key; }
  toString() { return `${this.constructor.name} ${this.key.name}`; }
}

function setField(edit, id, to, value) {
  if (value === null || value === undefined) {
    throw argumentError(`null cannot set ${id}: call the clear method of the field`);
  }
  const { tx, key, path } = edits.get(edit);
  tx.set(key, [...path, id], plain(value, id, to));
}

function clearField(edit, id) {
  const { tx, key, path } = edits.get(edit);
  tx.clear(key, [...path, id]);
}

/** The parts of an edited object, by name. */
export class PartsEdit {
  #owner;
  #id;
  #part;

  constructor(owner, id, part) {
    this.#owner = owner;
    this.#id = id;
    this.#part = part;
    Object.freeze(this);
  }

  /** The edit of one part, such as a member of a pool. */
  get(name) {
    const { tx, key, path } = edits.get(this.#owner);
    const Part = classOf(this.#part, "Edit");
    return new Part(tx, key, [...path, this.#id, String(name)]);
  }
}

// The classes of each module.

const built = new Map();

/** The class of a part kind, which can be in another module. */
function classOf(part, suffix = "") {
  const found = classesOf(part.module)[`${part.class}${suffix}`];
  if (found === undefined) throw argumentError(`the catalogue has no class ${part.class}${suffix} for ${part.kind}`);
  return found;
}

function interfaceOf(module) {
  const [error, json] = nativeAdaptor().interfaceModule(module);
  if (error !== null) throw makeError(error);
  return JSON.parse(json);
}

function named(value, name) {
  Object.defineProperty(value, "name", { value: name });
  return value;
}

function constant(target, name, value) {
  Object.defineProperty(target, name, { value, enumerable: true });
}

/** Builds the classes of one kind: the read class, and the edit class of a kind that the library can manage. */
function buildKind(kind) {
  const Read = named(class extends KindObject {}, kind.class);
  constant(Read, "KIND", kind.kind);
  constant(Read, "ACCESS", kind.access);
  fieldsOf.set(Read, kind.fields);
  const Edit = named(class extends KindEdit {}, `${kind.class}Edit`);
  constant(Edit, "KIND", kind.kind);
  for (const field of kind.fields) {
    const { name, id, form, part, editable, clear, to } = field;
    if (form === "parts") {
      Object.defineProperty(Read.prototype, name, { get() { return readParts(this, id, part); } });
      if (editable && part.access === "manage") {
        Object.defineProperty(Edit.prototype, name, { get() { return new PartsEdit(this, id, part); } });
      }
      continue;
    }
    const convert = READ[form] ?? text;
    Object.defineProperty(Read.prototype, name, { get() { return readField(this, id, convert); } });
    if (editable) {
      Object.defineProperty(Edit.prototype, name, {
        get() { throw argumentError(`${id}: an edit holds only changes; read the field from the view`); },
        set(value) { setField(this, id, to, value); },
      });
      Object.defineProperty(Edit.prototype, clear, { value: named(function () { clearField(this, id); }, clear) });
    }
  }
  return kind.access === "manage" ? [[kind.class, Read], [`${kind.class}Edit`, Edit]] : [[kind.class, Read]];
}

/**
 * The classes of one module of the catalogue, such as `ltm`, by name. The first call builds them from the compiled
 * catalogue of the native module, and each later call gives the same classes.
 */
export function classesOf(module) {
  let classes = built.get(module);
  if (classes === undefined) {
    const found = interfaceOf(module);
    classes = Object.freeze(Object.fromEntries(found.kinds.flatMap(buildKind)));
    built.set(module, classes);
  }
  return classes;
}

/** The digest of the compiled catalogue of the native module, as `sha256:` and hex. */
export function interfaceDigest(module) {
  return interfaceOf(module).digest;
}

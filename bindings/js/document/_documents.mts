// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The base of the generated classes of the documents.
//
// `bigip-control-generate js-documents` writes one module for each engine, such as `bigip-control/document/as3`: a
// table of its classes. `define` builds the classes from the table. The library says which class each block has and
// where each link leads. Each property is a getter on the prototype, and each object is frozen.

import type { InspectOptionsStylized } from "node:util";
import "../adaptor/native.mjs";
import { native, offline, unwrap } from "../adaptor/call.mjs";
import { argumentError, localError } from "../adaptor/errors.mjs";
import type { ViewHandle } from "../adaptor/host.mjs";
import { keyFrom } from "../adaptor/key.mjs";
import { viewOf } from "../adaptor/view.mjs";
import type { View } from "../adaptor/view.mjs";
import { FixedMap, frozen, inspect, made, mark, onlyLibrary, shown } from "../internal.mjs";
import type { Inspect } from "../internal.mjs";
import { objectAt, objectIn } from "../model/_kinds.mjs";
import type { KindObject } from "../model/_kinds.mjs";
import type { JsonValue } from "../model/_values.mjs";

export type { JsonValue, KindObject, View };

/** A word of a set that can have others. An editor still suggests the known words. */
export type Word<W extends string> = W | (string & {});

/** A pointer to a value at another place of the document, such as `/Credentials/0/tag`. */
export type Pointer = `/${string}`;

/** The JSON of a block. */
export interface JsonObject { readonly [name: string]: JsonValue }

/** What does not follow the types. It never has a value of the document. */
export interface Finding {
  /** The JSON pointer of the value. It has `*` in the place of a name that is a secret. */
  readonly path: string;
  /** An `error` is a wrong type. A `warning` can be correct for another version of the engine. */
  readonly level: "error" | "warning";
  readonly rule: Word<"type" | "unknown_property" | "unknown_class" | "missing" | "unknown_word" | "limit" | "read_only">;
  /** The types that the value can have, for the rule `type`. */
  readonly expected?: readonly string[];
  /** The property, for the rules `missing` and `unknown_class`. */
  readonly property?: string;
  /** The finding as a sentence. */
  readonly text: string;
}

/** A class of a block, such as `as3.Pool`. */
export type DocumentClass<T extends DocumentObject = DocumentObject> = Function & { readonly prototype: T };

type Target =
  | { readonly in: "document"; readonly path: string; readonly class: string | null; readonly expected: boolean }
  | { readonly in: "device"; readonly path: string; readonly kinds: readonly string[] }
  | { readonly in: "word" | "missing" };

interface Link { readonly path: string; readonly name: string; readonly target: Target }

interface Reply {
  readonly engine: string;
  readonly version: string;
  readonly blocks: readonly { readonly path: string; readonly class: string }[];
  readonly links: readonly Link[];
  readonly findings: readonly Finding[];
}

/** The facts of a property. */
interface Facts {
  readonly required?: true;
  readonly default?: JsonValue;
  /** The older name of the property. */
  readonly old?: string;
  /** The path and the kinds of the object of the device that the engine uses if the property is not there. */
  readonly device?: readonly [path: string, kinds: readonly string[]];
  readonly secret?: true;
  /** A type that has more than one form in the JSON. The engine can also take a text for a number, for example. */
  readonly form?: "time" | "text" | "number" | "flag" | "structure";
  /** The source gives no type to the value, or to a value in it. */
  readonly free?: true;
  /** The property is `in` the link of the property `of`. */
  readonly in?: string;
  readonly of?: string;
}

interface More {
  readonly others?: Facts & { readonly as: "objects" | "entries" };
  readonly abstract?: true;
  readonly secretName?: true;
  /** `view` is a document with native objects. A block gives its main `object`, or each of its `nativeObjects`. */
  readonly native?: readonly ("view" | "object" | "nativeObjects")[];
}

type ClassRow = readonly [name: string, id: string, parent: string | null, properties: Record<string, Facts>, more: More];

/** A class with the facts of each property, also of those that it inherits. */
interface Built { readonly id: string; readonly Class: Constructor; readonly properties: ReadonlyMap<string, Facts>; readonly more: More }

type Constructor = new (token: symbol, node: DocumentNode) => DocumentObject;

const builtOf = new WeakMap<Function, Built>();
const builtBy = (object: DocumentObject): Built | undefined => builtOf.get(object.constructor);

const isObject = (value: unknown): value is JsonObject =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const join = (path: string, name: string | number): string =>
  `${path}/${String(name).replaceAll("~", "~0").replaceAll("/", "~1")}`;

const stepsOf = (path: string): string[] =>
  path.split("/").slice(1).map(step => step.replaceAll("~1", "/").replaceAll("~0", "~"));

/** The own value of a name, or undefined. */
function own(value: JsonValue | undefined, name: string): JsonValue | undefined {
  if (typeof value !== "object" || value === null) return undefined;
  return Object.hasOwn(value, name) ? (value as JsonObject)[name] : undefined;
}

const wrong = (what: string): Error => localError("invalid", "bigip.document.type", what);

/** The parsed document, with the answers of the library. Only this module sees it. */
class Source {
  readonly classes: ReadonlyMap<string, Built>;
  readonly json: JsonValue;
  readonly reply: Reply;
  readonly #ids: ReadonlyMap<string, string>;
  readonly #links: ReadonlyMap<string, Link>;
  readonly #objects = new Map<string, DocumentObject>();
  readonly #wrong: ReadonlyMap<string, Finding>;
  /** The program read the whole document, and not one block. */
  readonly #whole: boolean;
  #native: { readonly view: View; readonly handle: ViewHandle } | null = null;
  /** The links to each path. */
  #users: Map<string, Link[]> | null = null;

  constructor(engine: string, classes: ReadonlyMap<string, Built>, json: JsonValue, root?: string) {
    this.classes = classes;
    this.#whole = root === undefined || classes.get(root)?.more.native?.includes("view") === true;
    this.json = json;
    this.reply = frozen(offline<Reply>("document_read", { engine, class: root, document: json }));
    this.#ids = new Map(this.reply.blocks.map(block => [block.path, block.class]));
    this.#links = new Map(this.reply.links.map(link => [link.path, link]));
    this.#wrong = new Map(this.reply.findings.filter(({ rule }) => rule === "type").map(one => [one.path, one]));
  }

  at(path: string): JsonValue | undefined {
    return stepsOf(path).reduce<JsonValue | undefined>(own, this.json);
  }

  /** The object of a block. The same block always gives the same object. */
  object(path: string): DocumentObject {
    let object = this.#objects.get(path);
    if (object === undefined) {
      const built = this.classes.get(this.#ids.get(path) ?? "");
      const Class = built === undefined || built.more.abstract ? UnknownObject : built.Class;
      object = new (Class as unknown as Constructor)(made, new DocumentNode(made, this, path));
      this.#objects.set(path, object);
    }
    return object;
  }

  isBlock(path: string): boolean { return this.#ids.has(path); }

  /** Each block of the document that has a class. */
  *blocks(): Generator<DocumentObject> { for (const { path } of this.reply.blocks) yield this.object(path); }

  /** The nearest block at a path or above it. */
  above(path: string): DocumentObject | null {
    for (let at = path; ; at = at.slice(0, at.lastIndexOf("/"))) {
      if (this.isBlock(at) || (at === "" && isObject(this.json))) return this.object(at);
      if (at === "") return null;
    }
  }

  /** The link of a value: the text itself, or a property of its block such as `use`. */
  link(path: string, value: JsonValue): Link | undefined {
    if (typeof value === "string") return this.#links.get(path);
    if (!isObject(value)) return undefined;
    return ["use", "bigip", "cm", "link"].map(name => this.#links.get(join(path, name))).find(link => link !== undefined);
  }

  /** The view of the native objects of the document. */
  native(): { readonly view: View; readonly handle: ViewHandle } {
    if (this.#native === null) {
      if (!this.#whole) throw argumentError("a block has a native object only in its whole document");
      const text = JSON.stringify(this.json);
      const { engine } = this.reply;
      const raw = unwrap(engine === "do" ? native().documentView(engine, text) : native().declaredView(text));
      this.#native = { view: viewOf(raw), handle: raw.handle as ViewHandle };
    }
    return this.#native;
  }

  /** The native object at an index of a block, the main one first, or null after the last one. */
  nativeObject(path: string, at = 0): KindObject | null {
    const { view, handle } = this.native();
    if (this.reply.engine === "do") {
      const key = unwrap(native().viewDocumentObject(handle, this.#nativePath(path), at));
      return key && objectAt(view, keyFrom(key));
    }
    const index = /^\/resources\/(\d+)$/.exec(path)?.[1];
    if (index === undefined) throw argumentError("a resource has an object only in its whole document");
    return objectAt(view, keyFrom(unwrap(native().viewDeclared(handle, Number(index)))));
  }

  nativeObjects(path: string): readonly KindObject[] {
    const objects: KindObject[] = [];
    for (let object; (object = this.nativeObject(path, objects.length)) !== null;) objects.push(object);
    return Object.freeze(objects);
  }

  /** The library gives a block with a secret name the name `hidden-1`, by its place among them. */
  #nativePath(path: string): string {
    const isHidden = (id: string): boolean => this.classes.get(id)?.more.secretName === true;
    if (!isHidden(this.#ids.get(path) ?? "")) return path;
    const hidden = this.reply.blocks.filter(block => isHidden(block.class));
    return `${path.slice(0, path.lastIndexOf("/"))}/hidden-${hidden.findIndex(block => block.path === path) + 1}`;
  }

  usersOf(path: string): readonly Link[] {
    if (this.#users === null) {
      this.#users = new Map();
      for (const link of this.reply.links) {
        if (link.target.in !== "document") continue;
        const users = this.#users.get(link.target.path);
        if (users) users.push(link);
        else this.#users.set(link.target.path, [link]);
      }
    }
    return this.#users.get(path) ?? [];
  }

  /** A path for a person. It has `*` in the place of a name that is a secret. */
  shown(path: string): string { return this.#masked(path) || "the document"; }

  #masked(path: string): string {
    let real = "";
    let text = "";
    for (const step of stepsOf(path)) {
      real = join(real, step);
      const secret = this.classes.get(this.#ids.get(real) ?? "")?.more.secretName;
      text = secret ? `${text}/*` : join(text, step);
    }
    return text;
  }

  /** What a link leads to. */
  follow(link: Link, facts: Facts): unknown {
    const { target } = link;
    const at = this.shown(link.path);
    switch (target.in) {
      case "word": return link.name;
      case "device": return new DeviceLink(made, link.name, target.kinds);
      case "missing":
        throw localError("not-found", "bigip.document.no-object", `${at}: the document does not have the object`);
      default:
        if (!target.expected) throw wrong(`${at}: the object has another class than the link can lead to`);
        if (this.isBlock(target.path)) return this.object(target.path);
        return this.value(target.path, this.at(target.path) as JsonValue, facts);
    }
  }

  /** The place that a pointer names, from the declaration that has the value. */
  #pointed(path: string, text: string, facts: Facts): unknown {
    const steps = stepsOf(path);
    for (let length = steps.length; length >= 0; length--) {
      const base = steps.slice(0, length).reduce(join, "");
      if (own(this.at(base), "class") !== "Device") continue;
      const target = base + text;
      const found = this.at(target);
      // A pointer to a pointer has no end that is sure.
      if (found !== undefined && !(typeof found === "string" && found.startsWith("/"))) {
        return this.value(target, found, facts);
      }
    }
    throw localError("not-found", "bigip.document.no-object",
      `${this.shown(path)}: the pointer leads to no value of the document`);
  }

  /** A value as its type in JavaScript. */
  value(path: string, value: JsonValue, facts: Facts): unknown {
    // Objects with a secret name share a path in the findings, so an error of one counts for each of them.
    const problem = this.#wrong.get(this.#masked(path));
    if (problem) throw wrong(problem.text);
    const link = this.link(path, value);
    if (link) return this.follow(link, facts);
    if (Array.isArray(value)) {
      return Object.freeze(value.map((one, index) => this.value(join(path, index), one, facts)));
    }
    if (isObject(value)) {
      if (this.isBlock(path)) {
        const object = this.object(path);
        if (!(object instanceof UnknownObject)) return object;
        throw wrong(`${this.shown(path)}: the word that selects the class is not known`);
      }
      if (facts.free) return value;
      if (this.#unknown(path)) throw wrong(`${this.shown(path)}: the word that selects the class is not known`);
      return new FixedMap(Object.entries(value).map(([name, one]) => [name, this.value(join(path, name), one, facts)]));
    }
    if (typeof value !== "string") return facts.form === "text" && value !== null ? String(value) : value;
    switch (facts.form) {
      case "time": {
        const date = new Date(value);
        if (Number.isNaN(date.getTime())) throw wrong(`${this.shown(path)}: expected time`);
        return date;
      }
      case "number":
        if (value.startsWith("/")) return this.#pointed(path, value, facts);
        return value.trim() !== "" && Number.isFinite(Number(value)) ? Number(value) : value;
      case "flag":
        if (value.startsWith("/")) return this.#pointed(path, value, facts);
        return value === "true" || value === "false" ? value === "true" : value;
      case "structure":
        return value.startsWith("/") ? this.#pointed(path, value, facts) : value;
      default: return value;
    }
  }

  /** Whether the library could not select the class of a block. */
  #unknown(path: string): boolean {
    return this.reply.findings.some(one => one.rule === "unknown_class" && one.path === path);
  }
}

const sourceOf = new WeakMap<DocumentNode, Source>();
const source = (node: DocumentNode): Source => sourceOf.get(node) as Source;

/** An object that names another one. */
export interface DocumentUser {
  /** The nearest block that has the link. */
  readonly object: DocumentObject;
  /** The JSON pointer of the link, such as `/web/app/service/pool`. */
  readonly path: string;
}

/** The place of a block in its document. A block has it as `node`, so that it can have a property of any name. */
export class DocumentNode {
  /** The JSON pointer of the block, such as `/web/app/pool`. */
  readonly path: string;

  /** @internal */
  constructor(token: symbol, document: Source, path: string) {
    onlyLibrary(token, "parse gives the objects of a document");
    this.path = path;
    sourceOf.set(this, document);
    Object.freeze(this);
  }

  /** The name that the document gives to the block, such as `pool`. */
  get name(): string { return stepsOf(this.path).at(-1) ?? ""; }
  /** The block that has this one, or null for the whole document. */
  get parent(): DocumentObject | null {
    return this.path === "" ? null : source(this).above(this.path.slice(0, this.path.lastIndexOf("/")));
  }
  /** The JSON of the block as the document has it, with its secrets. It is frozen. */
  get json(): JsonObject { return source(this).at(this.path) as JsonObject; }
  /** Each link of the document that leads to the block. */
  get usedBy(): readonly DocumentUser[] {
    return Object.freeze(source(this).usersOf(this.path).map(({ path }) =>
      Object.freeze({ object: source(this).above(path) as DocumentObject, path })));
  }
  /** Whether the document gives the property. If not, a read gives its default or null. */
  has(property: string): boolean {
    const old = builtBy(source(this).object(this.path))?.properties.get(property)?.old;
    return Object.hasOwn(this.json, property) || (old !== undefined && Object.hasOwn(this.json, old));
  }
  toString(): string { return source(this).shown(this.path); }
}

/**
 * A block of a document. Each property is a getter with the name in the document. A property that is not there gives its
 * default, or null. A link gives its object. A read throws an `InvalidError` for a value of a wrong type or a required
 * property that is not there, and a `NotFoundError` for a link that leads to nothing.
 */
export class DocumentObject {
  /** The place of the block, its JSON and its users. */
  readonly node: DocumentNode;

  /** Only `parse` makes objects. */
  protected constructor(token: symbol, node: DocumentNode) {
    onlyLibrary(token, "parse gives the objects of a document");
    this.node = node;
    Object.freeze(this);
  }

  /** The JSON of the block as the document has it, with its secrets. */
  toJSON(): JsonObject { return this.node.json; }
  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown(`${this.constructor.name} ${this.node}`, () => contentOf(this), depth, options, show);
  }
}

/** A block whose class the types do not have. `node.json` has its properties. */
export class UnknownObject extends DocumentObject {
  declare protected readonly unknown: true;
}

function read(object: DocumentObject, name: string, facts: Facts): unknown {
  const { node } = object;
  const { json } = node;
  if (facts.of !== undefined) return own(own(json, facts.of), facts.in as string) ?? facts.default ?? null;
  const used = Object.hasOwn(json, name) || facts.old === undefined ? name : facts.old;
  const value = own(json, used);
  if (value !== undefined) return source(node).value(join(node.path, used), value, facts);
  if (facts.default !== undefined) return facts.default;
  if (facts.device) return new DeviceLink(made, ...facts.device);
  if (facts.required) throw localError("invalid", "bigip.document.missing", `${node}: ${name} is missing`);
  return null;
}

/** Whether a name of the document is one of the properties of the class. */
function isProperty({ properties }: Built, name: string): boolean {
  return properties.has(name) || [...properties.values()].some(facts => facts.old === name);
}

/** The properties that are there, for a person. It follows no link, it never throws and it shows no secret. */
function contentOf(object: DocumentObject): object {
  const { node } = object;
  const from = source(node);
  const built = builtBy(object);
  const content: Record<string, unknown> = {};
  for (const [name, value] of Object.entries(node.json)) {
    const path = join(node.path, name);
    const facts = built?.properties.get(name) ?? [...built?.properties.values() ?? []].find(({ old }) => old === name);
    const others = facts ? undefined : built?.more.others;
    if (!facts && !others) {
      content[name] = mark("<unknown>");
      continue;
    }
    if (built?.more.native && facts?.free) {
      content[name] = mark("<the properties of object>");
      continue;
    }
    let title = stepsOf(from.shown(path)).at(-1) as string;
    // Each name that is a secret has a row of its own.
    while (Object.hasOwn(content, title)) title += "*";
    content[title] = visible(from, path, value, facts ?? others as Facts);
  }
  return content;
}

function visible(from: Source, path: string, value: JsonValue, facts: Facts): unknown {
  if (facts.secret) return mark("<secret>");
  const link = from.link(path, value);
  if (link) return link.name;
  if (Array.isArray(value)) return value.map((one, index) => visible(from, join(path, index), one, facts));
  if (from.isBlock(path)) return from.object(path);
  try {
    const own = from.value(path, value, facts);
    return own instanceof Map
      ? new Map(Object.entries(value as JsonObject).map(([name, one]) => [name, visible(from, join(path, name), one, facts)]))
      : own;
  } catch {
    return mark("<not valid>");
  }
}

/** The kinds of a link whose objects are in no partition. */
const BARE: ReadonlySet<string> = new Set(["auth/partition", "auth/user", "sys/provision"]);

/** An object of a device that a document names with its path. */
export class DeviceLink<T extends KindObject = KindObject> {
  /** The full path, such as `/Common/http`, or the ID of an object that has no path. */
  readonly path: string;
  /** The address in the REST service, if the document names the object with one. */
  readonly address: string | null;
  /** The kinds that the object can have. `ltm/monitor/*` is each monitor. It is empty if the types do not say. */
  readonly kinds: readonly string[];
  declare protected readonly target: T;

  /** @internal */
  constructor(token: symbol, name: string, kinds: readonly string[]) {
    onlyLibrary(token, "a read of a link gives a DeviceLink");
    const isAddress = /^(https?:\/\/|\/mgmt\/)/.test(name);
    this.address = isAddress ? name : null;
    if (isAddress) this.path = name.replace(/[?#].*$/, "").replace(/^.*\//, "").replaceAll("~", "/");
    else this.path = name.startsWith("/") || kinds.some(kind => BARE.has(kind)) ? name : `/Common/${name}`;
    this.kinds = kinds;
    Object.freeze(this);
  }

  /**
   * The object in a view of the device. A `NotLoadedError` if the load did not read a kind that the object can have, and
   * a `NotFoundError` if the device does not have the object. No I/O.
   */
  find(view: View): T { return objectIn(view, this.kinds, this.path) as T; }

  toString(): string { return this.path; }
  toJSON(): string { return this.path; }
  /** @internal */
  [inspect](_: number, options: InspectOptionsStylized): string {
    return `DeviceLink ${options.stylize(this.path, "string")}`;
  }
}

/** The objects of a block by the names that the document gives, in the order of the document. */
export class Objects<T extends DocumentObject = DocumentObject> extends FixedMap<string, T | UnknownObject> {
  static override readonly name: string = "Objects";

  /** The objects of one class, such as `tenant.objects.of(as3.Application)`. */
  of<U extends T>(kind: DocumentClass<U>): ReadonlyMap<string, U> {
    return new FixedMap([...this].filter((entry): entry is [string, U & T] => entry[1] instanceof kind));
  }
}

function objectsOf(object: DocumentObject): Objects {
  const { node } = object;
  const names = Object.entries(node.json).filter(([name, value]) =>
    isObject(value) && !isProperty(builtBy(object) as Built, name));
  return new Objects(names.map(([name]) => [name, source(node).object(join(node.path, name))]));
}

function entriesOf(object: DocumentObject, facts: Facts): ReadonlyMap<string, unknown> {
  const { node } = object;
  const names = Object.entries(node.json).filter(([name]) => !isProperty(builtBy(object) as Built, name));
  return new FixedMap(names.map(([name, value]) => [name, source(node).value(join(node.path, name), value, facts)]));
}

/** A document of an engine that extends BIG-IP, with its objects, its links and its check. It cannot change. */
export class Document<R = unknown> {
  /** The engine, such as `as3`. */
  readonly engine: string;
  /** The version of the engine that the types are from. */
  readonly version: string;
  /** What does not follow the types. If it has no `error`, a read of a property gives no `InvalidError` for a type. */
  readonly findings: readonly Finding[];
  readonly #source: Source;

  /** @internal */
  constructor(token: symbol, source: Source) {
    onlyLibrary(token, "parse gives a Document");
    this.#source = source;
    this.engine = source.reply.engine;
    this.version = source.reply.version;
    this.findings = source.reply.findings;
    Object.freeze(this);
  }

  /** The object of the whole document, or an array of them. */
  get root(): R {
    const { json } = this.#source;
    return (isObject(json) ? this.#source.object("") : this.#source.value("", json, {})) as R;
  }

  /** Each block of one class, at any depth, in the order of the document. */
  all<T extends DocumentObject>(kind: DocumentClass<T>): T[] {
    return [...this.#source.blocks()].filter((object): object is T => object instanceof kind);
  }

  /** The block at a JSON pointer, such as `/web/app/pool`, or undefined. */
  at(pointer: string): DocumentObject | undefined {
    if (pointer !== "" && !pointer.startsWith("/")) throw argumentError("a JSON pointer starts with /");
    return isObject(this.#source.at(pointer)) ? this.#source.object(pointer) : undefined;
  }

  /** The document as the program gave it, with its secrets. */
  toJSON(): JsonValue { return this.#source.json; }
  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown("Document", () => ({ engine: this.engine, findings: this.findings, root: this.root }), depth, options, show);
  }
}

/** The JSON of a document, as a copy that cannot change. An error does not show the text, which can have a secret. */
function parsed(document: string | object): JsonValue {
  if (typeof document !== "string" && (typeof document !== "object" || document === null)) {
    throw argumentError("parse takes the JSON text of a document or its parsed value");
  }
  try {
    return frozen(JSON.parse(typeof document === "string" ? document : JSON.stringify(document)));
  } catch {
    throw argumentError("the document is not JSON");
  }
}

function build([name, id, , rows, more]: ClassRow, above: Built | undefined): Built {
  const Base = (above?.Class ?? DocumentObject) as unknown as Constructor;
  const Class = class extends Base {};
  Object.defineProperty(Class, "name", { value: name });
  const properties = new Map([...above?.properties ?? [], ...Object.entries(rows)]);
  for (const [property, facts] of Object.entries(rows)) {
    Object.defineProperty(Class.prototype, property, {
      configurable: true, get(this: DocumentObject) { return read(this, property, facts); },
    });
  }
  const { others } = more;
  if (others) {
    Object.defineProperty(Class.prototype, others.as, {
      configurable: true,
      get(this: DocumentObject) { return others.as === "objects" ? objectsOf(this) : entriesOf(this, others); },
    });
  }
  for (const member of more.native ?? []) {
    const get = {
      view(this: DocumentObject) { return source(this.node).native().view; },
      object(this: DocumentObject) { return source(this.node).nativeObject(this.node.path); },
      nativeObjects(this: DocumentObject) { return source(this.node).nativeObjects(this.node.path); },
    }[member];
    Object.defineProperty(Class.prototype, member, { configurable: true, get });
  }
  const built = { id, Class, properties, more };
  builtOf.set(Class, built);
  return built;
}

/** Builds the classes of one engine, by name, from its table. */
export function define(engine: string, rows: readonly ClassRow[]): Readonly<Record<string, any>> {
  const classes = new Map<string, Built>();
  const exports: Record<string, unknown> = {
    parse(document: string | object, kind?: DocumentClass) {
      const id = kind === undefined ? undefined : builtOf.get(kind)?.id;
      // A word of the document selects the variant, so the library takes the class that has it.
      const base = id?.split(":", 1)[0];
      if (kind !== undefined && (base === undefined || base.includes(".") || classes.get(id as string)?.Class !== kind)) {
        throw argumentError(`parse takes a class of ${engine} that has a name of its own`);
      }
      const read = new Document(made, new Source(engine, classes, parsed(document), base));
      if (kind !== undefined && !(read.root instanceof kind)) throw wrong(`the document is not a ${kind.name}`);
      return read;
    },
  };
  for (const row of rows) {
    const built = build(row, classes.get(row[2] ?? ""));
    classes.set(row[1], built);
    exports[row[0]] = built.Class;
  }
  return Object.freeze(exports);
}

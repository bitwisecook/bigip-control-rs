// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Helpers for more than one layer. The package does not export this module.

import type { InspectOptionsStylized } from "node:util";
import { localError } from "./adaptor/errors.mjs";

/**
 * The options of a call, after a check of their names. A misspelt name in settings from a file passes the compiler, and
 * without this check it would have no effect. Each name of `needed` must have a value.
 */
export function optionsOf<T extends object>(
  options: T | null | undefined, names: readonly string[], needed: readonly string[] = [],
): Partial<T> {
  const given: Partial<T> = options ?? {};
  if (typeof given !== "object") throw localError("invalid", "bigip.call.option", "the options are an object");
  const unknown = Object.keys(given).filter(name => !names.includes(name));
  if (unknown.length > 0) {
    throw localError("invalid", "bigip.call.option",
      `unknown option ${unknown.join(", ")}: this call takes ${names.join(", ")}`);
  }
  const missing = needed.filter(name => (given as Record<string, unknown>)[name] == null);
  if (missing.length > 0) {
    throw localError("invalid", "bigip.call.option", `this call needs ${missing.join(", ")}`);
  }
  return given;
}

/** The options of a call that needs each of them. */
export function neededOf<T extends object>(options: T, names: readonly string[]): T {
  return optionsOf(options, names, names) as T;
}

/** Freezes a value and each value in it. */
export function frozen<T>(value: T): T {
  if (value !== null && typeof value === "object" && !Object.isFrozen(value)) {
    Object.values(value).forEach(frozen);
    Object.freeze(value);
  }
  return value;
}

/** The method that `console.log` and `util.inspect` of Node.js call. Other platforms do not use it. */
export const inspect: unique symbol = Symbol.for("nodejs.util.inspect.custom");

export type Inspect = (value: unknown, options: InspectOptionsStylized) => string;

/** The text of `title`, then the value of `content` in the form of the caller. */
export function shown(
  title: string, content: () => unknown, depth: number, options: InspectOptionsStylized, show: Inspect,
): string {
  return depth < 0 ? options.stylize(`[${title}]`, "special") : `${title} ${show(content(), options)}`;
}

/** Text without quotes in the output of `inspect`, such as `<unread>`. */
export const mark = (text: string): object => ({
  [inspect]: (_: number, options: InspectOptionsStylized) => options.stylize(text, "special"),
});

/** A value for `JSON.stringify`: each `bigint` is its digits as text, and each `Map` is an object. */
export function plainOf(value: unknown): unknown {
  if (typeof value === "bigint") return String(value);
  if (Array.isArray(value)) return value.map(plainOf);
  if (value === null || typeof value !== "object") return value;
  if ("toJSON" in value && typeof value.toJSON === "function") return value.toJSON();
  const entries = value instanceof Map ? [...value] : Object.entries(value);
  return Object.fromEntries(entries.map(([name, item]) => [name, plainOf(item)]));
}

/** The text of a document that a program gives as text or as an object. */
export const textOf = (document: unknown): string =>
  typeof document === "string" ? document : JSON.stringify(document);

const sealed = new WeakSet<object>();

/** A map that cannot change. */
export class FixedMap<K, V> extends Map<K, V> {
  /** The name that `console.log` shows. */
  static override readonly name: string = "ReadonlyMap";

  constructor(entries: Iterable<readonly [K, V]> = []) {
    super(entries);
    sealed.add(this);
    Object.freeze(this);
  }

  override set(key: K, value: V): this {
    if (sealed.has(this)) throw localError("invalid", "bigip.call.argument", "a view cannot change");
    return super.set(key, value);
  }

  override delete(): never { throw localError("invalid", "bigip.call.argument", "a view cannot change"); }
  override clear(): never { throw localError("invalid", "bigip.call.argument", "a view cannot change"); }
}

/** Only the library makes an object of a class with this token. */
export const made = Symbol("made");

/** Refuses `new` from a program. `how` says what gives the object. */
export function onlyLibrary(token: unknown, how: string): void {
  if (token !== made) throw localError("invalid", "bigip.call.argument", how);
}

// SPDX-License-Identifier: MIT

// Helpers for more than one layer. The package does not export this module.

import { bindingError } from "./adaptor/errors.mjs";

/**
 * The options of a call, after a check of their names. A misspelt name in settings from a file passes the compiler, and
 * without this check it would have no effect. Each name of `needed` must have a value.
 */
export function optionsOf(options, names, needed = []) {
  options ??= {};
  if (typeof options !== "object") throw bindingError("invalid", "bigip.call.option", "the options are an object");
  const unknown = Object.keys(options).filter(name => !names.includes(name));
  if (unknown.length > 0) {
    throw bindingError("invalid", "bigip.call.option",
      `unknown option ${unknown.join(", ")}: this call takes ${names.join(", ")}`);
  }
  const missing = needed.filter(name => options[name] === undefined || options[name] === null);
  if (missing.length > 0) {
    throw bindingError("invalid", "bigip.call.option", `this call needs ${missing.join(", ")}`);
  }
  return options;
}

/** Apply a function to the result of a read. The async form gives a Promise of the result. */
export function then(result, change) {
  return result instanceof Promise ? result.then(change) : change(result);
}

export function frozen(value) {
  if (value !== null && typeof value === "object" && !Object.isFrozen(value)) {
    Object.values(value).forEach(frozen);
    Object.freeze(value);
  }
  return value;
}

/** The function of each Exchange, for Connection.exchange. */
export const senders = new WeakMap();

/** The method that `console.log` and `util.inspect` of Node.js call. Other platforms do not use it. */
export const inspect = Symbol.for("nodejs.util.inspect.custom");

/** A method for `inspect`: the text of `title`, then the value of `content` in the form of the caller. */
export function shownAs(title, content) {
  return function (depth, options, show) {
    const text = title(this);
    return depth < 0 ? options.stylize(`[${text}]`, "special") : `${text} ${show(content(this), options)}`;
  };
}

/** Text without quotes in the output of `inspect`, such as `<unread>`. */
export const mark = text => ({ [inspect]: (_, options) => options.stylize(text, "special") });

/** A value for `JSON.stringify`: each `bigint` is its digits as text, and each `Map` is an object. */
export function plainOf(value) {
  if (typeof value === "bigint") return String(value);
  if (Array.isArray(value)) return value.map(plainOf);
  if (value === null || typeof value !== "object") return value;
  if (typeof value.toJSON === "function") return value.toJSON();
  const entries = value instanceof Map ? [...value] : Object.entries(value);
  return Object.fromEntries(entries.map(([name, item]) => [name, plainOf(item)]));
}

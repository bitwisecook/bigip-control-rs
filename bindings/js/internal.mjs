// SPDX-License-Identifier: MIT

// Helpers for more than one layer. The package does not export this module.

/** Apply a function to the result of a read. A driver of the user gives a Promise of the result. */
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

/** The function of each CustomRestDriver, for the front door. */
export const senders = new WeakMap();

const warned = new Set();

/** Warns one time for each name that goes away. */
export function deprecated(name, replacement) {
  if (warned.has(name)) return;
  warned.add(name);
  const text = `${name} is deprecated and goes in the next minor version: use ${replacement}`;
  if (typeof globalThis.process?.emitWarning === "function") {
    globalThis.process.emitWarning(text, { type: "DeprecationWarning", code: "BIGIP_CONTROL_DEPRECATED" });
  } else {
    globalThis.console?.warn?.(`DeprecationWarning: ${text}`);
  }
}

// SPDX-License-Identifier: MIT

// Helpers for more than one layer. The package does not export this module.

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

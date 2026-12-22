// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The connection and the options of each driver. The package does not export this module.

const connected = new WeakMap();

/** Keeps `{ kind, connection, tmui, asm, shell, format, passphrase }` for a driver. */
export function connectDriver(driver, options) { connected.set(driver, Object.freeze(options)); }

/** The connection and the options of a driver, or undefined for another value. */
export function connectionOf(driver) { return connected.get(driver); }

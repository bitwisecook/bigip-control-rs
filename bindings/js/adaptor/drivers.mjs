// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drivers of Adaptor.open as the native module reads them.

import { asyncInSync, host, isAsyncFunction } from "./call.mjs";
import { bindingError } from "./errors.mjs";
import { ArchiveDriver, RestDriver, TmctlDriver, TmshDriver, TmuiDriver, connectionOf } from "../transport/transport.mjs";

/**
 * A connection as the native module reads it: `[kind, ...]`. An exchange becomes the function that the native module
 * calls, in the form of the entry.
 */
function nativeConnection(connection, sync) {
  const spec = connection._spec;
  switch (spec[0]) {
  case "fixture": return ["fixture", spec[1]._handle];
  case "exchange": {
    const [, send, verifiesTls] = spec;
    if (sync && isAsyncFunction(send)) throw asyncInSync("exchange");
    return ["exchange", host?.exchange(send, sync) ?? send, verifiesTls];
  }
  case "shell":
  case "asm": return [spec[0], nativeConnection(spec[1], sync)];
  case "account": return ["account", nativeConnection(spec[1], sync), spec[2]];
  default: return [...spec];
  }
}

const optional = (connection, sync) => connection === null ? null : nativeConnection(connection, sync);

/** A driver as the native module reads it: `[kind, connection, tmui, asm, shell, format, secret, source, version]`. */
function nativeDriver(driver, sync) {
  if (driver instanceof TmuiDriver) {
    throw new TypeError("a TmuiDriver is the tmui option of a RestDriver or a TmshDriver");
  }
  if (!(driver instanceof RestDriver || driver instanceof TmshDriver || driver instanceof TmctlDriver ||
      driver instanceof ArchiveDriver)) {
    throw new TypeError("a driver is a RestDriver, TmshDriver, TmctlDriver or ArchiveDriver over a Connection");
  }
  const over = connectionOf(driver);
  if (over === undefined) {
    throw new TypeError("Adaptor.open takes a driver over a Connection, such as new RestDriver(Connection.https(...))");
  }
  return [over.kind, nativeConnection(over.connection, sync), optional(over.tmui?.connection ?? null, sync),
    optional(over.asm, sync), optional(over.shell, sync), over.format, over.passphrase?.secret ?? null,
    over.passphrase?.source ?? null, over.passphrase?.version ?? null];
}

/**
 * The drivers of `Adaptor.open`, keyed by authority in an object or a Map: one driver, or a list in order. The native
 * module gets `[authority, driver]` for each driver, in order.
 */
export function nativeDrivers(drivers, sync) {
  const entries = drivers instanceof Map ? [...drivers] : Object.entries(drivers ?? {});
  return entries.flatMap(([authority, value]) => {
    const list = Array.isArray(value) ? value : [value];
    if (list.length === 0) throw bindingError("invalid", "bigip.adaptor.drivers", `${authority} has no driver`);
    return list.map(driver => [String(authority), nativeDriver(driver, sync)]);
  });
}

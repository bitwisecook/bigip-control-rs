// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drivers and the settings as the native module reads them, and the raw operations of a driver.

import { asyncInSync, envelope, host, io, isAsyncFunction, native, openEnvelope } from "./call.mjs";
import { argumentError, localError } from "./errors.mjs";
import { connectionOf } from "../transport/options.mjs";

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

/** A driver as the native module reads it: `[kind, connection, tmui, asm, shell, format, secret, source, version]`. */
function nativeDriver(driver, sync) {
  const over = connectionOf(driver);
  if (over?.kind === "tmui") throw argumentError("a TmuiDriver is the tmui option of a RestDriver or a TmshDriver");
  if (over === undefined) throw argumentError("a driver is a RestDriver, TmshDriver, TmctlDriver or ArchiveDriver");
  const optional = connection => connection === null ? null : nativeConnection(connection, sync);
  return [over.kind, nativeConnection(over.connection, sync), optional(over.tmui?.connection ?? null),
    optional(over.asm), optional(over.shell), over.format, over.passphrase?.secret ?? null,
    over.passphrase?.source ?? null, over.passphrase?.version ?? null];
}

/** The names of the settings that each call over a driver takes. */
export const SETTINGS = ["secrets", "credentials"];

/** The resolver and the credentials function of the settings as the native module calls them, each of them or null. */
export function nativeSettings(settings, sync) {
  const secrets = settings?.secrets ?? null;
  const resolve = secrets === null || typeof secrets === "function" ? secrets : secrets.resolve;
  if (secrets !== null && typeof resolve !== "function") {
    throw argumentError("secrets is a resolver with resolve(lookup), or a function");
  }
  if (sync && isAsyncFunction(resolve)) throw asyncInSync("resolver");
  const password = settings?.credentials ?? null;
  if (password !== null && typeof password !== "function") throw argumentError("credentials is a function");
  if (sync && isAsyncFunction(password)) throw asyncInSync("credentials function");
  return [
    resolve === null ? null : host?.resolver(resolve === secrets ? resolve : resolve.bind(secrets), sync) ?? null,
    password === null ? null : host?.credentials(password, sync) ?? null,
  ];
}

/**
 * The drivers of `Adaptor.open`, keyed by authority in an object or a Map: one driver, or a list in order. The native
 * module gets `[authority, driver]` for each driver, in order.
 */
export function nativeDrivers(drivers, sync) {
  const entries = drivers instanceof Map ? [...drivers] : Object.entries(drivers ?? {});
  return entries.flatMap(([authority, value]) => {
    const list = Array.isArray(value) ? value : [value];
    if (list.length === 0) throw localError("invalid", "bigip.adaptor.drivers", `${authority} has no driver`);
    return list.map(driver => [String(authority), nativeDriver(driver, sync)]);
  });
}

function raw(start, operation, input, options, sync) {
  return io(sync, options, (form, call) =>
    start(form, call, ...nativeSettings(options, form), envelope(operation, input)), SETTINGS,
  (reply, failure) => openEnvelope(reply, failure, "maybe-delivered"));
}

/** Runs one raw operation on the connection of a driver, and gives its result in the form of the entry. */
export function overDriver(driver, operation, input, options, sync = false) {
  return raw((form, call, ...rest) => native().driverInvoke(form, call, nativeDriver(driver, form), ...rest),
    operation, input, options, sync);
}

/** Runs one operation of a connected estate, with one driver for each authority. */
export function overDrivers(drivers, operation, input, options) {
  return raw((form, call, ...rest) => native().driversInvoke(form, call, nativeDrivers(drivers, form), ...rest),
    operation, input, options, false);
}

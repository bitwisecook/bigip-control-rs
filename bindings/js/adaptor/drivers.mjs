// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drivers and the providers as the native module reads them, and the raw operations of a driver.

import { openEnvelope } from "../errors.mjs";
import { asyncInSync, envelope, host, io, isAsyncFunction, native } from "./call.mjs";
import { bindingError } from "./errors.mjs";
import { Providers } from "./providers.mjs";
import { connectionOf } from "../transport/options.mjs";
import { then } from "../internal.mjs";

/**
 * A connection as the native module reads it: `[kind, ...]`. An exchange becomes the function that the native module
 * calls, in the form of the entry. `failed` gets the error of an exchange.
 */
function nativeConnection(connection, sync, failed) {
  const spec = connection._spec;
  switch (spec[0]) {
  case "fixture": return ["fixture", spec[1]._handle];
  case "exchange": {
    const [, send, verifiesTls] = spec;
    if (sync && isAsyncFunction(send)) throw asyncInSync("exchange");
    return ["exchange", host?.exchange(send, sync, failed) ?? send, verifiesTls];
  }
  case "shell":
  case "asm": return [spec[0], nativeConnection(spec[1], sync, failed)];
  case "account": return ["account", nativeConnection(spec[1], sync, failed), spec[2]];
  default: return [...spec];
  }
}

/** A driver as the native module reads it: `[kind, connection, tmui, asm, shell, format, secret, source, version]`. */
function nativeDriver(driver, sync, failed) {
  const over = connectionOf(driver);
  if (over?.kind === "tmui") throw new TypeError("a TmuiDriver is the tmui option of a RestDriver or a TmshDriver");
  if (over === undefined) throw new TypeError("a driver is a RestDriver, TmshDriver, TmctlDriver or ArchiveDriver");
  const optional = connection => connection === null ? null : nativeConnection(connection, sync, failed);
  return [over.kind, nativeConnection(over.connection, sync, failed), optional(over.tmui?.connection ?? null),
    optional(over.asm), optional(over.shell), over.format, over.passphrase?.secret ?? null,
    over.passphrase?.source ?? null, over.passphrase?.version ?? null];
}

/** The resolver and the credentials function of the providers as the native module calls them, each of them or null. */
export function nativeProviders(providers, sync) {
  if (providers !== null && !(providers instanceof Providers)) throw new TypeError("expected Providers");
  const secrets = providers?._secrets ?? null;
  const resolve = secrets === null || typeof secrets === "function" ? secrets : secrets.resolve;
  if (sync && isAsyncFunction(resolve)) throw asyncInSync("resolver");
  const password = providers?._credentials ?? null;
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
export function nativeDrivers(drivers, sync, failed) {
  const entries = drivers instanceof Map ? [...drivers] : Object.entries(drivers ?? {});
  return entries.flatMap(([authority, value]) => {
    const list = Array.isArray(value) ? value : [value];
    if (list.length === 0) throw bindingError("invalid", "bigip.adaptor.drivers", `${authority} has no driver`);
    return list.map(driver => [String(authority), nativeDriver(driver, sync, failed)]);
  });
}

function raw(start, operation, input, options, sync) {
  const providers = options?.providers ?? null;
  let cause;
  const failed = error => { cause = error; };
  return then(io(sync, options, (form, call) =>
    start(form, call, failed, ...nativeProviders(providers, form), envelope(operation, input)), ["providers"]),
  reply => openEnvelope(reply, cause));
}

/**
 * Runs one raw operation on the connection of a driver, and gives its result in the form of the entry. The error of an
 * exchange is the cause of the `BindingError`.
 */
export function overDriver(driver, operation, input, options, sync = false) {
  return raw((form, call, failed, ...rest) =>
    native().driverInvoke(form, call, nativeDriver(driver, form, failed), ...rest), operation, input, options, sync);
}

/** Runs one operation of a connected estate, with one driver for each authority. */
export function overDrivers(drivers, operation, input, options) {
  return raw((form, call, failed, ...rest) =>
    native().driversInvoke(form, call, nativeDrivers(drivers, form, failed), ...rest), operation, input, options, false);
}

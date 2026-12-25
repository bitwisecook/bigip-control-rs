// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import "../adaptor/native.mjs";

import type { ArchiveDriver, RestDriver, TmshDriver } from "./transport.mjs";

export { CachedDriver, DriverList } from "./composed.mjs";
export type { AnyDriver, CacheOptions } from "./composed.mjs";
export { Connection } from "./connection.mjs";
export type { ConnectionKind, HttpsOptions } from "./connection.mjs";
export { Exchange, RestRequest } from "./exchange.mjs";
export type { ExchangeAnswer, ExchangeLike, RestAnswer, RestSender } from "./exchange.mjs";
export { TmctlDriver, TmuiDriver } from "./options.mjs";
export type { ArchiveFormat, ConnectedDriver, NameOption } from "./options.mjs";
export { ArchiveDriver, RestDriver, TmshDriver } from "./transport.mjs";
export type { ArchiveOptions, RestOptions, TmshOptions } from "./transport.mjs";

/** A driver of configuration: of one authority of an `Estate`, for example. */
export type Driver = ArchiveDriver | RestDriver | TmshDriver;

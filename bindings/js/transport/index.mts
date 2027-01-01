// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import "../adaptor/native.mjs";

import type { ArchiveDriver, RestDriver, TmshDriver } from "./transport.mjs";

export { Connection } from "./connection.mjs";
export type { ConnectionKind, HttpsOptions } from "./connection.mjs";
export { inspectTLSHandshake, probeTLSHandshake } from "./tls-handshake.mjs";
export { observeHTTP } from "./http-probe.mjs";
export { httpProbeReceipt } from "./http-probe-receipt.mjs";
export type { HTTPProbeReceipt, HTTPProbeTarget } from "./http-probe-receipt.mjs";
export type {
  HTTPProbeEvidence, HTTPProbeMethod, HTTPProbeProtocol, HTTPProbeRequest, HTTPProbeTrust, HTTPProbeVerifiedTrust,
} from "./http-probe.mjs";
export type {
  TLSConnection, TLSHandshakeObservation, TLSHandshakeOptions, TLSInspection, TLSSNIMode, TLSSocketAddress,
} from "./tls-handshake.mjs";
export { Exchange, RestRequest } from "./exchange.mjs";
export type { ExchangeAnswer, ExchangeLike, RestAnswer, RestSender } from "./exchange.mjs";
export { TmctlDriver, TmuiDriver } from "./options.mjs";
export type { ArchiveFormat, ConnectedDriver, NameOption } from "./options.mjs";
export { ArchiveDriver, RestDriver, TmshDriver } from "./transport.mjs";
export type { ArchiveOptions, RestOptions, TmshOptions } from "./transport.mjs";

/** A driver of configuration: of one authority of an `Estate`, for example. */
export type Driver = ArchiveDriver | RestDriver | TmshDriver;

export { captureTLSHandshake } from "./capture-tls-handshake.mjs";
export { reviewTLSHandshake } from "./tls-handshake-receipt.mjs";
export type { TLSHandshakeReceipt, TLSHandshakeReview, TLSHandshakeSelection, TLSHandshakeTarget }
  from "./tls-handshake-receipt.mjs";

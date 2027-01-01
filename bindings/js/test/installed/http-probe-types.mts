// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { observeHTTP, type HTTPProbeEvidence, type HTTPProbeRequest } from "bigip-control/transport";
import { observeHTTP as observeSync } from "bigip-control/sync";

const probe = {
  endpoint: "192.0.2.10:443", authority: "checkout.example",
  vantage: "fixture", scopeRevision: "checkout-v2", protocol: "HTTP/3",
  trust: { mode: "tls", leafSHA256: new Uint8Array(32) }, timeoutMs: 1000,
} satisfies HTTPProbeRequest;

export const asyncResult = (): Promise<HTTPProbeEvidence> => observeHTTP(probe);
export const syncResult = (): HTTPProbeEvidence => observeSync(probe);
export const elapsed = (result: HTTPProbeEvidence): bigint => result.headersElapsedNs;
export const fingerprint = (result: HTTPProbeEvidence): Uint8Array | undefined => result.verified?.leafSHA256;

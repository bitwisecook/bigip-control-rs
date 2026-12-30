// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { argumentError } from "../adaptor/errors.mjs";
import { frozen } from "../internal.mjs";
import type { HTTPProbeEvidence, HTTPProbeMethod, HTTPProbeProtocol } from "./http-probe.mjs";

/** Complete request identity for one native vantage. */
export interface HTTPProbeTarget {
  readonly vantage: string;
  readonly scopeRevision: string;
  readonly endpoint: string;
  readonly authority: string;
  readonly resource: string;
  readonly httpHost: string | null;
  readonly protocol: HTTPProbeProtocol;
  readonly method: HTTPProbeMethod;
}

/** JSON-safe response evidence supplied by an authorized host. */
export interface HTTPProbeReceipt {
  readonly target: HTTPProbeTarget;
  readonly peer: string;
  readonly local: string | null;
  readonly observedProtocol: HTTPProbeProtocol;
  readonly status: number;
  readonly headers: readonly (readonly [string, string])[];
  /** Null for cleartext. Fingerprints are 64 hexadecimal characters. */
  readonly verified: {
    readonly name: string;
    readonly leafSHA256: string;
    readonly rootsSHA256: string | null;
  } | null;
  /** Unsigned decimal Unix nanoseconds. */
  readonly startedAtUnixNs: string;
  /** Unsigned decimal elapsed nanoseconds until complete headers. */
  readonly headersElapsedNs: string;
}

function digest(value: Uint8Array): string {
  if (value.length !== 32) throw argumentError("expected a SHA-256 digest");
  return Array.from(value, byte => byte.toString(16).padStart(2, "0")).join("");
}

/** Project owned native probe evidence for an authenticated host channel or a saved capture. */
export function httpProbeReceipt(evidence: HTTPProbeEvidence): HTTPProbeReceipt {
  const {
    vantage, scopeRevision, endpoint, authority, resource, httpHost, requestedProtocol, method,
    peer, local, observedProtocol, status, headers, verified, startedAtUnixNs, headersElapsedNs,
  } = evidence;
  return frozen({
    target: { vantage, scopeRevision, endpoint, authority, resource, httpHost, protocol: requestedProtocol, method },
    peer, local, observedProtocol, status,
    headers: headers.map(([key, value]) => [key, value] as const),
    verified: verified === null ? null : {
      name: verified.name,
      leafSHA256: digest(verified.leafSHA256),
      rootsSHA256: verified.rootsSHA256 === null ? null : digest(verified.rootsSHA256),
    },
    startedAtUnixNs: startedAtUnixNs.toString(), headersElapsedNs: headersElapsedNs.toString(),
  });
}

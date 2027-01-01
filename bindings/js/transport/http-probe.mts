// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { native, unwrap } from "../adaptor/call.mjs";
import { argumentError, localError, rangeError } from "../adaptor/errors.mjs";
import type { HTTPProbeInput, RawHTTPProbeEvidence } from "../adaptor/host.mjs";
import { optionsOf } from "../internal.mjs";

/** The exact protocol to use on the wire. */
export type HTTPProbeProtocol = "HTTP/1.0" | "HTTP/1.1" | "HTTP/2" | "HTTP/3";
/** Permitted methods for collecting response headers. */
export type HTTPProbeMethod = "HEAD" | "GET";

/** The trust policy applied to the response socket. */
export type HTTPProbeTrust =
  | { readonly mode: "plain" }
  | {
    readonly mode: "tls";
    /** Optional exclusive private PEM roots. By default uses the public Web PKI bundle. */
    readonly caPem?: string;
    /** Optional exact 32-byte SHA-256 digest of the DER leaf. */
    readonly leafSHA256?: Uint8Array;
  };

/** A single reviewed request to a literal socket address. */
export interface HTTPProbeRequest {
  readonly vantage: string;
  readonly scopeRevision: string;
  /** A literal IPv4 or bracketed IPv6 address and port. */
  readonly endpoint: string;
  /** HTTP authority and TLS verification name. */
  readonly authority: string;
  /** Origin-form path and optional query. Defaults to "/". */
  readonly resource?: string;
  /** Optional HTTP/1.x Host override. */
  readonly httpHost?: string;
  /** Defaults to HTTP/1.1. */
  readonly protocol?: HTTPProbeProtocol;
  /** Defaults to HEAD. */
  readonly method?: HTTPProbeMethod;
  /** Defaults to TLS with the public Web PKI bundle. */
  readonly trust?: HTTPProbeTrust;
  /** Positive whole milliseconds through receipt of complete response headers. */
  readonly timeoutMs: number;
}

/** Verified certificate evidence from the exact response socket. */
export interface HTTPProbeVerifiedTrust {
  readonly name: string;
  readonly leafSHA256: Uint8Array;
  readonly rootsSHA256: Uint8Array | null;
}

/** Owned evidence from one application probe. */
export interface HTTPProbeEvidence {
  readonly vantage: string;
  readonly scopeRevision: string;
  readonly endpoint: string;
  readonly authority: string;
  readonly resource: string;
  readonly httpHost: string | null;
  readonly peer: string;
  readonly local: string | null;
  /** Probe start in Unix nanoseconds. */
  readonly startedAtUnixNs: bigint;
  /** Monotonic time through receipt of the complete headers. */
  readonly headersElapsedNs: bigint;
  readonly requestedProtocol: HTTPProbeProtocol;
  readonly observedProtocol: HTTPProbeProtocol;
  readonly method: HTTPProbeMethod;
  /** Null for cleartext. */
  readonly verified: HTTPProbeVerifiedTrust | null;
  /** Any observed HTTP status, including redirects and errors. */
  readonly status: number;
  readonly headers: readonly (readonly [name: string, value: string])[];
}

const protocols = [undefined, "HTTP/1.0", "HTTP/1.1", "HTTP/2", "HTTP/3"] as const;
const methods = [undefined, "HEAD", "GET"] as const;

function input(request: HTTPProbeRequest): HTTPProbeInput {
  const required = ["endpoint", "vantage", "scopeRevision", "authority", "timeoutMs"];
  const {
    endpoint, vantage, scopeRevision, authority, timeoutMs, resource = "/", httpHost = "",
    protocol = "HTTP/1.1", method = "HEAD", trust = { mode: "tls" },
  } = optionsOf(
    request, [...required, "resource", "httpHost", "protocol", "method", "trust"], required,
  ) as HTTPProbeRequest;
  const wireProtocol = protocols.indexOf(protocol);
  const wireMethod = methods.indexOf(method);
  if (wireProtocol < 1 || wireMethod < 1) throw argumentError("invalid HTTP probe protocol or method");
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1) {
    throw rangeError("the HTTP probe timeout must be a positive safe integer in milliseconds");
  }
  if (trust?.mode !== "tls" && trust?.mode !== "plain") throw argumentError("invalid HTTP probe trust mode");
  if (trust.mode === "plain") optionsOf(trust, ["mode"]);
  const { caPem = "", leafSHA256 = null } = trust.mode === "tls"
    ? optionsOf(trust, ["mode", "caPem", "leafSHA256"])
    : {};
  for (const value of [endpoint, vantage, scopeRevision, authority, resource, httpHost, caPem]) {
    if (typeof value !== "string" || value.includes("\0")) {
      throw argumentError("HTTP probe text must be a string without NUL bytes");
    }
  }
  return [endpoint, vantage, scopeRevision, authority, resource, httpHost, caPem, leafSHA256,
    wireProtocol, wireMethod, trust.mode === "tls" ? 2 : 1, timeoutMs];
}

function nanoseconds([seconds, fraction]: readonly [bigint, number]): bigint {
  return seconds * 1_000_000_000n + BigInt(fraction);
}

function evidence({
  startedAt, headersElapsed, requestedProtocol, observedProtocol, method, verified, headers, ...record
}: RawHTTPProbeEvidence): HTTPProbeEvidence {
  const requested = protocols[requestedProtocol];
  const observed = protocols[observedProtocol];
  const verb = methods[method];
  if (!requested || !observed || !verb) {
    throw localError("internal", "bigip.protocol.internal", "invalid native HTTP probe evidence");
  }
  return Object.freeze({
    ...record, requestedProtocol: requested, observedProtocol: observed, method: verb,
    startedAtUnixNs: nanoseconds(startedAt), headersElapsedNs: nanoseconds(headersElapsed),
    verified: verified === null ? null : Object.freeze(verified),
    headers: Object.freeze(headers.map(header => Object.freeze(header))),
  });
}

/**
 * Collect response headers from a single pinned native socket.
 * The probe verifies the requested protocol and any configured TLS trust. It
 * uses a native job and does not block the JavaScript event loop.
 */
export async function observeHTTP(request: HTTPProbeRequest): Promise<HTTPProbeEvidence> {
  return evidence(unwrap(await native().observeHTTP(false, ...input(request))));
}

/** Synchronous variant of {@link observeHTTP} for the sync entry. */
export function observeHTTPSync(request: HTTPProbeRequest): HTTPProbeEvidence {
  return evidence(unwrap(native().observeHTTP(true, ...input(request))));
}

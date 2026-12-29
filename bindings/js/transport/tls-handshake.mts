// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { native, unwrap } from "../adaptor/call.mjs";
import { argumentError, rangeError } from "../adaptor/errors.mjs";
import type { RawTLSHandshake } from "../adaptor/host.mjs";
import { neededOf } from "../internal.mjs";

/** Whether to send the verification name in the TLS SNI extension. */
export type TLSSNIMode = "send" | "omit";

/** Trust and time limits for one connection to a serving listener. */
export interface TLSHandshakeOptions {
  readonly verificationName: string;
  readonly sni: TLSSNIMode;
  /** PEM text for the only certificate authorities that the probe trusts. */
  readonly caPem: string;
  /** A positive integer in milliseconds for the connection and handshake. */
  readonly timeoutMs: number;
}

/** Owned evidence from one fresh, verified handshake. */
export interface TLSHandshakeObservation {
  readonly endpoint: string;
  readonly verifiedName: string;
  readonly sni: TLSSNIMode;
  /** Connection start time in Unix nanoseconds. */
  readonly startedAtUnixNs: bigint;
  /** The fingerprint of the trusted CA root set, as 32 bytes. */
  readonly trustRootsSHA256: Uint8Array;
  /** DER encoding of the certificate returned by the peer. */
  readonly leafDER: Uint8Array;
}

function input(endpoint: string, options: TLSHandshakeOptions): [string, string, boolean, string, number] {
  const { verificationName, sni, caPem, timeoutMs } =
    neededOf(options, ["verificationName", "sni", "caPem", "timeoutMs"]);
  for (const [label, value] of [["TLS endpoint", endpoint], ["verification name", verificationName], ["CA PEM", caPem]]) {
    if (typeof value !== "string" || value.includes("\0")) {
      throw argumentError(`the ${label} must be a string without NUL bytes`);
    }
  }
  if (sni !== "send" && sni !== "omit") throw argumentError("the TLS SNI mode must be send or omit");
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1) {
    throw rangeError("the TLS probe timeout must be a positive safe integer in milliseconds");
  }
  return [endpoint, verificationName, sni === "send", caPem, timeoutMs];
}

function observe({ startedAt: [seconds, nanoseconds], ...record }: RawTLSHandshake): TLSHandshakeObservation {
  return Object.freeze({ ...record, startedAtUnixNs: seconds * 1_000_000_000n + BigInt(nanoseconds) });
}

/**
 * Verify a fresh TLS connection to a literal socket address with port.
 * Both SNI modes verify the DNS name against the explicit PEM trust roots.
 * The probe sends no application data. Attribute the physical serving
 * member independently when the endpoint is shared across devices.
 */
export async function probeTLSHandshake(
  endpoint: string, options: TLSHandshakeOptions,
): Promise<TLSHandshakeObservation> {
  const request = input(endpoint, options);
  return observe(unwrap(await native().probeTLSHandshake(false, ...request)));
}

/** Synchronous variant of {@link probeTLSHandshake} for the sync entry. */
export function probeTLSHandshakeSync(endpoint: string, options: TLSHandshakeOptions): TLSHandshakeObservation {
  const request = input(endpoint, options);
  return observe(unwrap(native().probeTLSHandshake(true, ...request)));
}

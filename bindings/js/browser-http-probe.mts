// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { offline } from "./adaptor/call.mjs";
import { argumentError, rangeError } from "./adaptor/errors.mjs";
import { readFromHost } from "./browser-host.mjs";
import { frozen } from "./internal.mjs";
import type { HTTPProbeEvidence } from "./transport/http-probe.mjs";
import type { HTTPProbeReceipt, HTTPProbeTarget } from "./transport/http-probe-receipt.mjs";

/** Independently reviewed trust for the native response socket. */
export type HTTPProbeTrustPolicy =
  | { readonly mode: "plain" }
  | {
    readonly mode: "tls";
    /** Exact root-set digest in hex, or null for the public Web PKI bundle. */
    readonly rootsSHA256: string | null;
    /** Optional exact serving leaf digest in hex. */
    readonly leafSHA256?: string;
  };

/** A target and an inclusive start window in the authorized host's wall clock. */
export interface HTTPProbeSelection {
  readonly target: HTTPProbeTarget;
  readonly trust: HTTPProbeTrustPolicy;
  readonly timeoutMs: number;
  readonly notBeforeUnixNs: bigint;
  readonly notAfterUnixNs: bigint;
}

/** A caller-authenticated and authorized host that enforces the requested native vantage. */
export type HostedHTTPProbe = (
  selection: HTTPProbeSelection, signal?: AbortSignal,
) => PromiseLike<HTTPProbeReceipt>;

const maxNanos = (1n << 64n) * 1_000_000_000n - 1n;

function nanos(value: bigint): string {
  if (typeof value !== "bigint" || value < 0n || value > maxNanos) {
    throw rangeError("expected unsigned nanoseconds within the supported range");
  }
  return value.toString();
}

function detached<T>(value: T): T {
  const wire = JSON.stringify(value);
  // A bounded receipt has at most 32 allowlisted pairs of at most 1024 ASCII bytes.
  // Leave room for escaped characters, socket identities, scope, and timestamps.
  if (wire === undefined || wire.length > 256 * 1024) {
    throw rangeError("HTTP probe evidence exceeds the verification input limit");
  }
  return JSON.parse(wire);
}

function prepare(input: HTTPProbeSelection) {
  if (!input || !Number.isSafeInteger(input.timeoutMs) || input.timeoutMs < 1) {
    throw argumentError("the HTTP probe timeout must be a positive safe integer in milliseconds");
  }
  const { notBeforeUnixNs, notAfterUnixNs, ...scope } = input;
  const wire = detached({ ...scope, notBeforeUnixNs: nanos(notBeforeUnixNs), notAfterUnixNs: nanos(notAfterUnixNs) });
  return { wire, host: frozen({ ...wire, notBeforeUnixNs, notAfterUnixNs }) };
}

function bytes(value: string): Uint8Array {
  return Uint8Array.from(value.match(/../g)!, pair => parseInt(pair, 16));
}

function admit(selection: ReturnType<typeof prepare>["wire"], captured: HTTPProbeReceipt): HTTPProbeEvidence {
  // Verify a detached projection and retain only that same projection.
  const receipt = detached(captured);
  offline("http_probe_verify", { selection, receipt });
  const {
    target: { protocol, httpHost, ...target }, peer, local, observedProtocol, status,
    verified, headers, startedAtUnixNs, headersElapsedNs,
  } = receipt;
  return Object.freeze({
    ...target, httpHost: httpHost ?? null, peer, local: local ?? null,
    requestedProtocol: protocol, observedProtocol, status,
    startedAtUnixNs: BigInt(startedAtUnixNs), headersElapsedNs: BigInt(headersElapsedNs),
    verified: verified == null ? null : Object.freeze({
      name: verified.name,
      leafSHA256: bytes(verified.leafSHA256),
      rootsSHA256: verified.rootsSHA256 == null ? null : bytes(verified.rootsSHA256),
    }),
    headers: Object.freeze(headers.map(([name, value]) => Object.freeze([name, value] as const))),
  });
}

/** Check a saved authorized-host receipt locally against an independently reviewed request. */
export function importHTTPProbeEvidence(
  selection: HTTPProbeSelection, receipt: HTTPProbeReceipt,
): HTTPProbeEvidence {
  return admit(prepare(selection).wire, receipt);
}

/** Request one receipt through an explicit host callback and verify it locally in Wasm. */
export async function readHostedHTTPProbe(
  selection: HTTPProbeSelection, read: HostedHTTPProbe, signal?: AbortSignal,
): Promise<HTTPProbeEvidence> {
  signal?.throwIfAborted();
  const approved = prepare(selection);
  offline("http_probe_review", approved.wire);
  const receipt = await readFromHost(() => read(approved.host, signal), signal);
  return admit(approved.wire, receipt);
}

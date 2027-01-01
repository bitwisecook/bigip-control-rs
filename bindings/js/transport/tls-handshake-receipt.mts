// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { offline } from "../adaptor/call.mjs";
import { rangeError } from "../adaptor/errors.mjs";
import { frozen } from "../internal.mjs";
import type { TLSSNIMode } from "./tls-handshake.mjs";

/** The exact native observation requested of one authorized host. */
export interface TLSHandshakeTarget {
  readonly vantage: string;
  readonly scopeRevision: string;
  readonly endpoint: string;
  readonly verificationName: string;
  readonly sni: TLSSNIMode;
  readonly timeoutMs: number;
}

/** Caller-reviewed constraints. Digests are hexadecimal. Times use the host's wall clock. */
export interface TLSHandshakeSelection {
  readonly target: TLSHandshakeTarget;
  readonly trustRootsSHA256: string;
  readonly leafSHA256?: string;
  readonly notBeforeUnixNs: bigint;
  readonly notAfterUnixNs: bigint;
}

/** The JSON-safe review passed to the authorized host. */
export interface TLSHandshakeReview extends Omit<TLSHandshakeSelection, "notBeforeUnixNs" | "notAfterUnixNs"> {
  readonly notBeforeUnixNs: string;
  readonly notAfterUnixNs: string;
}

/** Evidence from one native verified TLS socket. Byte fields use hexadecimal. */
export interface TLSHandshakeReceipt {
  readonly target: TLSHandshakeTarget;
  readonly peer: string;
  readonly local: string;
  readonly startedAtUnixNs: string;
  readonly trustRootsSHA256: string;
  readonly leafSHA256: string;
  readonly leafDER: string;
}

/** @internal Copy a bounded wire value before validation or transport. */
export function copyTLSWire<T>(value: T): T {
  const wire = JSON.stringify(value);
  if (wire === undefined || wire.length > 256 * 1024) {
    throw rangeError("TLS handshake evidence exceeds the verification input limit");
  }
  return frozen(JSON.parse(wire) as T);
}

/** @internal Check the wire constraints before handing them to any collector. */
export function checkedTLSReview(review: TLSHandshakeReview): TLSHandshakeReview {
  const copied = copyTLSWire(review);
  offline("tls_handshake_review", copied);
  return copied;
}

function nanos(value: bigint): string {
  if (typeof value !== "bigint" || value < 0n || value >= (1n << 64n) * 1_000_000_000n) {
    throw rangeError("expected unsigned nanoseconds within the supported range");
  }
  return value.toString();
}

/** Build an independently reviewed request usable by a native collector or browser. */
export function reviewTLSHandshake(selection: TLSHandshakeSelection): TLSHandshakeReview {
  const { notBeforeUnixNs, notAfterUnixNs, ...scope } = selection;
  return checkedTLSReview({
    ...scope, notBeforeUnixNs: nanos(notBeforeUnixNs), notAfterUnixNs: nanos(notAfterUnixNs),
  });
}

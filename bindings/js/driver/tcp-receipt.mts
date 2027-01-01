// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { offline } from "../adaptor/call.mjs";
import { rangeError } from "../adaptor/errors.mjs";
import { frozen } from "../internal.mjs";
import type { DeviceIdentity } from "../profile/profile.mjs";
import { tcpListenerScope, tcpOwnerScope, tcpRequest } from "./tcp.mjs";
import type { RawTCPSample, TCPListenerScope, TCPOwnerScope, TCPTuple, TCPWireRequest } from "./tcp.mjs";

/** The native checks the observation must include. */
export type TCPConnectionScope =
  | { readonly kind: "exact" }
  | { readonly kind: "owner"; readonly owner: TCPOwnerScope }
  | { readonly kind: "listener"; readonly listener: TCPListenerScope };

/** An independently reviewed physical member, observation scope and inclusive time window. */
export interface TCPConnectionSelection {
  readonly vantage: string;
  readonly scopeRevision: string;
  readonly expected: DeviceIdentity;
  readonly query: TCPTuple;
  readonly scope: TCPConnectionScope;
  readonly notBeforeUnixNs: bigint;
  readonly notAfterUnixNs: bigint;
}

/** The JSON-safe selection sent to the authorized host. Times are unsigned decimal nanoseconds. */
export interface TCPConnectionReview {
  readonly vantage: string;
  readonly scopeRevision: string;
  readonly request: TCPWireRequest;
  readonly notBeforeUnixNs: string;
  readonly notAfterUnixNs: string;
}

/** A checked native sample and the operation that obtained it. Authenticate the sender separately. */
export interface TCPConnectionReceipt {
  readonly vantage: string;
  readonly scopeRevision: string;
  readonly request: TCPConnectionReview["request"];
  readonly sample: RawTCPSample;
}

/** @internal Copy a bounded wire value before validation or transport. */
export function copyTCPWire<T>(value: T): T {
  const wire = JSON.stringify(value);
  if (wire === undefined || wire.length > 256 * 1024) {
    throw rangeError("TCP connection evidence exceeds the verification input limit");
  }
  return frozen(JSON.parse(wire) as T);
}

/** @internal Validate a received or previously stored review. */
export function checkedTCPReview(review: TCPConnectionReview): TCPConnectionReview {
  const copied = copyTCPWire(review);
  offline("tcp_evidence_review", copied);
  return copied;
}

function nanos(value: bigint): string {
  if (typeof value !== "bigint" || value < 0n || value >= (1n << 64n) * 1_000_000_000n) {
    throw rangeError("expected unsigned nanoseconds within the supported range");
  }
  return value.toString();
}

/** Build a checked, JSON-safe selection from local policy. This does no I/O. */
export function reviewTCPConnection(selection: TCPConnectionSelection): TCPConnectionReview {
  const { scope } = selection;
  const wireScope = scope.kind === "owner" ? tcpOwnerScope(scope.owner)
    : scope.kind === "listener" ? tcpListenerScope(scope.listener) : scope;
  return checkedTCPReview({
    vantage: selection.vantage, scopeRevision: selection.scopeRevision,
    request: tcpRequest(selection.expected, selection.query, wireScope),
    notBeforeUnixNs: nanos(selection.notBeforeUnixNs), notAfterUnixNs: nanos(selection.notAfterUnixNs),
  });
}

/** @internal Attach the exact native scope to the raw result of that read. */
export function captureTCPReceipt(review: TCPConnectionReview, sample: RawTCPSample): TCPConnectionReceipt {
  const receipt = copyTCPWire({
    vantage: review.vantage, scopeRevision: review.scopeRevision, request: review.request, sample,
  });
  offline("tcp_evidence_verify", { selection: review, receipt });
  return receipt;
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { native, unwrap } from "./call.mjs";
import { argumentError, rangeError } from "./errors.mjs";
import type { SlotHandle } from "./host.mjs";
import { decodeTLSHandshakeProof } from "./tls-rollout.mjs";
import type { TLSHandshakeProof, TLSRollout, TLSServingPath } from "./tls-rollout.mjs";
import { neededOf } from "../internal.mjs";
import { asyncTLSDispatch, syncTLSDispatch, tlsInspectionControl } from "../transport/tls-handshake.mjs";
import type { SyncTLSConnection, TLSConnection } from "../transport/tls-handshake.mjs";

/** Independent evidence read from the appliance while the verified socket is still open. */
export interface TLSServingAttribution {
  readonly member?: string | null;
  readonly selectorDigest?: string | null;
}

/** Connection and callback budget for one reviewed rollout path. */
export interface TLSServingOptions {
  /** Literal socket address with port. */
  readonly endpoint: string;
  /** PEM for the exclusive trusted CA root set. */
  readonly caPem: string;
  /** Positive integer deadline in milliseconds for the handshake and callback. */
  readonly timeoutMs: number;
}

function text(value: string, label: string): string {
  if (typeof value !== "string" || value.includes("\0")) {
    throw argumentError(`the ${label} must be a string without NUL bytes`);
  }
  return value;
}

function inputs(options: TLSServingOptions): [string, string, number] {
  const { endpoint, caPem, timeoutMs } = neededOf(options, ["endpoint", "caPem", "timeoutMs"]);
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1) {
    throw rangeError("the TLS serving timeout must be a positive safe integer in milliseconds");
  }
  return [text(endpoint, "TLS endpoint"), text(caPem, "CA PEM"), timeoutMs];
}

function accept(slot: SlotHandle, attribution: TLSServingAttribution): boolean {
  if (attribution === null || typeof attribution !== "object") throw argumentError("expected TLS serving attribution");
  const { member, selectorDigest } = attribution;
  return native().finishTLSServing(slot, {
    member: member == null ? null : text(member, "serving member"),
    selectorDigest: selectorDigest == null ? null : text(selectorDigest, "selector digest"),
  });
}

/** Fingerprint the PEM root set for use in the reviewed rollout's trust revision. */
export function tlsServingTrustRevision(caPem: string): string {
  return unwrap(native().tlsServingTrustRevision(text(caPem, "CA PEM")));
}

/**
 * Collect an owned receipt for one enrolled path. TLS derives the verified
 * name and SNI mode from the rollout. Read the actual member and selector
 * independently on the same connection. Return an empty object when unknown.
 */
export async function observeTLSServing(
  rollout: TLSRollout, path: TLSServingPath, options: TLSServingOptions,
  attribute: (connection: TLSConnection) => TLSServingAttribution | PromiseLike<TLSServingAttribution>,
): Promise<TLSHandshakeProof> {
  const ctl = tlsInspectionControl(accept);
  const dispatch = asyncTLSDispatch(attribute, ctl);
  const result = await native().observeTLSServing(false, rollout, path, ...inputs(options), dispatch).finally(ctl.stop);
  return decodeTLSHandshakeProof(ctl.result(result).observation);
}

/** Collect a receipt synchronously through the sync entry. */
export function observeTLSServingSync(
  rollout: TLSRollout, path: TLSServingPath, options: TLSServingOptions,
  attribute: (connection: SyncTLSConnection) => TLSServingAttribution,
): TLSHandshakeProof {
  const ctl = tlsInspectionControl(accept);
  const dispatch = syncTLSDispatch(attribute, ctl);
  const result = native().observeTLSServing(true, rollout, path, ...inputs(options), dispatch);
  return decodeTLSHandshakeProof(ctl.result(result).observation);
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { offline } from "./adaptor/call.mjs";
import { readFromHost } from "./browser-host.mjs";
import { checkedTLSReview, copyTLSWire } from "./transport/tls-handshake-receipt.mjs";
import type { TLSHandshakeReceipt, TLSHandshakeReview, TLSHandshakeTarget } from "./transport/tls-handshake-receipt.mjs";

/** A caller-authenticated host that can collect the reviewed handshake. */
export type HostedTLSHandshake = (
  review: TLSHandshakeReview, signal?: AbortSignal,
) => PromiseLike<TLSHandshakeReceipt>;

/** Verified receipt projection with owned certificate bytes. */
export interface TLSHandshakeEvidence {
  readonly target: TLSHandshakeTarget;
  readonly peer: string;
  readonly local: string;
  readonly startedAtUnixNs: bigint;
  readonly trustRootsSHA256: Uint8Array;
  readonly leafSHA256: Uint8Array;
  readonly leafDER: Uint8Array;
}

const bytes = (hex: string): Uint8Array =>
  Uint8Array.from(hex.match(/../g)!, pair => parseInt(pair, 16));

/** @internal Project a receipt after the SDK has verified it. */
export function tlsHandshakeEvidenceOf(receipt: TLSHandshakeReceipt): TLSHandshakeEvidence {
  return Object.freeze({
    ...receipt,
    startedAtUnixNs: BigInt(receipt.startedAtUnixNs),
    trustRootsSHA256: bytes(receipt.trustRootsSHA256),
    leafSHA256: bytes(receipt.leafSHA256),
    leafDER: bytes(receipt.leafDER),
  });
}

function admit(review: TLSHandshakeReview, captured: TLSHandshakeReceipt): TLSHandshakeEvidence {
  const receipt = copyTLSWire(captured);
  offline("tls_handshake_verify", { review, receipt });
  return tlsHandshakeEvidenceOf(receipt);
}

/** Check a saved authorized-host receipt locally in Wasm. */
export function importTLSHandshakeEvidence(review: TLSHandshakeReview, receipt: TLSHandshakeReceipt): TLSHandshakeEvidence {
  return admit(checkedTLSReview(review), receipt);
}

/** Request one receipt through an explicit host callback and check it in Wasm. */
export async function readHostedTLSHandshake(
  review: TLSHandshakeReview, read: HostedTLSHandshake, signal?: AbortSignal,
): Promise<TLSHandshakeEvidence> {
  signal?.throwIfAborted();
  const approved = checkedTLSReview(review);
  return admit(approved, await readFromHost(() => read(approved, signal), signal));
}

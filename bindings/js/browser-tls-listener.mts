// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { offline } from "./adaptor/call.mjs";
import { readFromHost } from "./browser-host.mjs";
import { tlsHandshakeEvidenceOf } from "./browser-tls-handshake.mjs";
import type { TLSHandshakeEvidence } from "./browser-tls-handshake.mjs";
import { checkedTLSListenerReview } from "./driver/tls-listener-receipt.mjs";
import type { TLSListenerBinding, TLSListenerReceipt, TLSListenerReview } from "./driver/tls-listener-receipt.mjs";
import { tcpSampleOf } from "./driver/tcp.mjs";
import type { TCPMatch, TCPSample } from "./driver/tcp.mjs";
import { copyTLSWire } from "./transport/tls-handshake-receipt.mjs";

/** A caller-authenticated collector authorized to inspect the requested listener. */
export type HostedTLSListener = (
  review: TLSListenerReview, signal?: AbortSignal,
) => PromiseLike<TLSListenerReceipt>;

/** One authorized host receipt with a verified handshake and one matching listener row. */
export interface TLSListenerEvidence {
  readonly handshake: TLSHandshakeEvidence;
  readonly routeDomain: number;
  readonly listener: TLSListenerBinding;
  readonly sample: TCPSample & { readonly result: Extract<TCPMatch, { match: "unique" }> };
}

function admit(review: TLSListenerReview, captured: TLSListenerReceipt): TLSListenerEvidence {
  const receipt = copyTLSWire(captured);
  offline("tls_listener_verify", { review, receipt });
  return Object.freeze({
    handshake: tlsHandshakeEvidenceOf(receipt.handshake),
    routeDomain: receipt.routeDomain,
    listener: receipt.listener,
    sample: tcpSampleOf(receipt.sample) as TLSListenerEvidence["sample"],
  });
}

/** Validate a stored combined receipt offline. */
export function importTLSListenerEvidence(review: TLSListenerReview, receipt: TLSListenerReceipt): TLSListenerEvidence {
  return admit(checkedTLSListenerReview(review), receipt);
}

/** Request a single joined receipt from an explicit host callback, then verify it offline. */
export async function readHostedTLSListener(
  review: TLSListenerReview, read: HostedTLSListener, signal?: AbortSignal,
): Promise<TLSListenerEvidence> {
  signal?.throwIfAborted();
  const approved = checkedTLSListenerReview(review);
  return admit(approved, await readFromHost(() => read(approved, signal), signal));
}

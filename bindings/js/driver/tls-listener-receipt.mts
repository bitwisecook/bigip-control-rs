// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { offline } from "../adaptor/call.mjs";
import { rangeError } from "../adaptor/errors.mjs";
import type { DeviceIdentity } from "../profile/profile.mjs";
import { copyTLSWire } from "../transport/tls-handshake-receipt.mjs";
import type { TLSHandshakeReceipt, TLSHandshakeReview } from "../transport/tls-handshake-receipt.mjs";
import { tcpListenerScope } from "./tcp.mjs";
import type { RawTCPSample, TCPListenerScope, TCPWireOwner } from "./tcp.mjs";

/** The caller-reviewed TLS target and exact native listener on its enrolled member. */
export interface TLSListenerSelection {
  readonly handshake: TLSHandshakeReview;
  readonly expected: DeviceIdentity;
  readonly routeDomain: number;
  readonly listener: TCPListenerScope;
}

/** The JSON-safe listener scope. Omitted ownership selects the system local-only group. */
export interface TLSListenerBinding {
  readonly virtualServer: string;
  readonly virtualAddress: string;
  readonly owner: TCPWireOwner | null;
}

/** The JSON-safe review for one combined TLS and TCP observation. */
export interface TLSListenerReview extends Omit<TLSListenerSelection, "listener"> {
  readonly listener: TLSListenerBinding;
}

/** Evidence collected by the authorized host while the verified socket stayed open. */
export interface TLSListenerReceipt {
  readonly handshake: TLSHandshakeReceipt;
  readonly routeDomain: number;
  readonly listener: TLSListenerBinding;
  readonly sample: RawTCPSample;
}

/** @internal Check a decoded review without contacting the device. */
export function checkedTLSListenerReview(review: TLSListenerReview): TLSListenerReview {
  const copied = copyTLSWire(review);
  offline("tls_listener_review", copied);
  return copied;
}

/** Build the bounded review from independently enrolled listener and TLS policy. */
export function reviewTLSListener(selection: TLSListenerSelection): TLSListenerReview {
  const { virtual_server, virtual_address, owner } = tcpListenerScope(selection.listener);
  return checkedTLSListenerReview({
    ...selection,
    listener: { virtualServer: virtual_server, virtualAddress: virtual_address, owner },
  });
}

/** @internal Prepare the native request without sending any traffic. */
export function tlsListenerRequest(review: TLSListenerReview, caPem: string) {
  if (typeof caPem !== "string" || caPem.length > 256 * 1024) {
    throw rangeError("expected bounded explicit PEM trust roots");
  }
  return { review: checkedTLSListenerReview(review), caPem };
}

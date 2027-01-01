// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { offline } from "./adaptor/call.mjs";
import { readFromHost } from "./browser-host.mjs";
import { frozen } from "./internal.mjs";
import { checkedTCPReview, copyTCPWire } from "./driver/tcp-receipt.mjs";
import type { TCPConnectionReceipt, TCPConnectionReview } from "./driver/tcp-receipt.mjs";
import { tcpSampleOf } from "./driver/tcp.mjs";
import type { TCPSample } from "./driver/tcp.mjs";

/** A caller-authenticated host that can perform the reviewed native read. */
export type HostedTCPConnection = (
  review: TCPConnectionReview, signal?: AbortSignal,
) => PromiseLike<TCPConnectionReceipt>;

/** A checked sample that retains the observation source and the actual native scope. */
export interface TCPConnectionEvidence extends TCPSample {
  readonly vantage: string;
  readonly scopeRevision: string;
  readonly request: TCPConnectionReview["request"];
}

function admit(review: TCPConnectionReview, captured: TCPConnectionReceipt): TCPConnectionEvidence {
  const receipt = copyTCPWire(captured);
  offline("tcp_evidence_verify", { selection: review, receipt });
  return frozen({
    ...tcpSampleOf(receipt.sample), vantage: receipt.vantage,
    scopeRevision: receipt.scopeRevision, request: receipt.request,
  });
}

/** Admit a saved receipt from the authorized host without contacting the device. */
export function importTCPConnectionEvidence(review: TCPConnectionReview, receipt: TCPConnectionReceipt): TCPConnectionEvidence {
  return admit(checkedTCPReview(review), receipt);
}

/** Request a single native TCP receipt from an explicit host and check it in Wasm. */
export async function readHostedTCPConnection(
  review: TCPConnectionReview, read: HostedTCPConnection, signal?: AbortSignal,
): Promise<TCPConnectionEvidence> {
  signal?.throwIfAborted();
  const approved = checkedTCPReview(review);
  return admit(approved, await readFromHost(() => read(approved, signal), signal));
}

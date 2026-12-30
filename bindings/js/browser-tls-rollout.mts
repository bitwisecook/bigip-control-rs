// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { offline } from "./adaptor/call.mjs";
import { rangeError } from "./adaptor/errors.mjs";
import { freezeTLSRollout } from "./adaptor/tls-rollout.mjs";
import type {
  TLSConfiguredInventory, TLSHandshakeProof, TLSRollout, TLSRolloutVerification,
} from "./adaptor/tls-rollout.mjs";

type WireVerification = Omit<TLSRolloutVerification, "evaluatedAt"> & { readonly evaluatedAt: string };
const limit = (1n << 64n) - 1n;

function seconds(value: bigint): string {
  if (typeof value !== "bigint" || value < 0n || value > limit) {
    throw rangeError("TLS rollout time must be an unsigned 64-bit bigint");
  }
  return value.toString();
}

/**
 * Reconcile configured and independently observed served certificate evidence in the browser's Wasm instance.
 *
 * Initialise the Wasm module and register its `invoke` export with `useModule` first. The verifier
 * uses only the supplied evidence and makes no network requests. Times are exact `bigint` Unix seconds.
 * A held rollout returns a report with `complete: false`.
 */
export function verifyTLSRollout(
  request: TLSRollout,
  inventory: TLSConfiguredInventory,
  proofs: readonly TLSHandshakeProof[],
  now: bigint,
): TLSRolloutVerification {
  const raw = offline<WireVerification>("tls_verify_rollout", {
    request: {
      ...request,
      evidenceNotBefore: seconds(request.evidenceNotBefore),
      leafExpiresAt: seconds(request.leafExpiresAt),
      maxEvidenceAge: seconds(request.maxEvidenceAge),
    },
    inventory: {
      ...inventory,
      selections: inventory.selections.map(row => ({ ...row, observedAt: seconds(row.observedAt) })),
    },
    proofs: proofs.map(row => ({ ...row, observedAt: seconds(row.observedAt) })),
    now: seconds(now),
  });
  return freezeTLSRollout({ ...raw, evaluatedAt: BigInt(raw.evaluatedAt) });
}

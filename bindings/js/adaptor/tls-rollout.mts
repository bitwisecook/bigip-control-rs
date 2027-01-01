// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { native, unwrap } from "./call.mjs";

/** How the listener selected a certificate. */
export type TLSSelector = "sni" | "default-profile" | "irule" | "ltm-policy";

// The one-based native discriminants follow these lists.
const selectors: readonly TLSSelector[] = ["sni", "default-profile", "irule", "ltm-policy"];

/** One approved physical route through a listener. */
export interface TLSServingPath {
  readonly member: string;
  readonly listener: string;
  readonly selector: TLSSelector;
  /** Qualified iRule or LTM policy path when the selector uses one. */
  readonly selectorObject?: string | null;
  /** Omit the server name to test the default profile without SNI. */
  readonly serverName?: string | null;
}

/** A normalised hexadecimal serial and the SHA-256 digest of a leaf certificate. */
export interface TLSLeafIdentity {
  readonly serial: string;
  readonly sha256: string;
}

/** Approved selector configuration and trust for a path. */
export interface TLSRequiredSelection {
  readonly path: TLSServingPath;
  readonly selectorDigest: string;
  readonly verificationName: string;
  readonly trustRevision: string;
}

/** Approved rollout generation, scope and evidence window in whole Unix seconds. */
export interface TLSRollout {
  readonly generation: string;
  readonly scopeRevision: string;
  readonly expectedLeaf: TLSLeafIdentity;
  readonly evidenceNotBefore: bigint;
  readonly leafExpiresAt: bigint;
  readonly maxEvidenceAge: bigint;
  readonly required: readonly TLSRequiredSelection[];
}

/** Configuration evidence for an independently observed path. */
export interface TLSConfiguredSelection {
  readonly path: TLSServingPath;
  readonly observedAt: bigint;
  readonly selectorDigest?: string | null;
  readonly leaf?: TLSLeafIdentity | null;
}

/** Configuration coverage and observed selection evidence. */
export interface TLSConfiguredInventory {
  readonly scopeRevision: string;
  readonly complete: boolean;
  readonly selections: readonly TLSConfiguredSelection[];
}

/** Evidence from one observed handshake, including actual member and trust attribution. */
export interface TLSHandshakeProof {
  readonly generation: string;
  readonly scopeRevision: string;
  readonly path: TLSServingPath;
  readonly servingMember?: string | null;
  readonly observedAt: bigint;
  readonly freshHandshake: boolean;
  readonly leaf?: TLSLeafIdentity | null;
  readonly selectorDigest?: string | null;
  readonly chainVerified: boolean;
  readonly trustRevision?: string | null;
  readonly verifiedName?: string | null;
}

/** A fleet-wide reason to withhold completion. */
export type TLSScopeHold =
  | "empty-scope" | "invalid-scope" | "outside-validity"
  | "incomplete-inventory" | "scope-revision-changed" | "unexpected-selection";

const scopeHolds: readonly TLSScopeHold[] = [
  "empty-scope", "invalid-scope", "outside-validity", "incomplete-inventory", "scope-revision-changed",
  "unexpected-selection",
];

/** The evidence outcome for one approved path. */
export type TLSSelectionStatus =
  | "absent-configuration" | "ambiguous-configuration" | "stale-configuration"
  | "unverified-selector" | "changed-selector" | "unknown-configured-leaf" | "wrong-configured-leaf"
  | "missing-handshake" | "unbound-handshake" | "stale-handshake" | "ambiguous-handshake"
  | "handshake-not-fresh" | "unverified-member" | "unverified-trust"
  | "unknown-served-leaf" | "wrong-served-leaf" | "verified";

const selectionStatuses: readonly TLSSelectionStatus[] = [
  "absent-configuration", "ambiguous-configuration", "stale-configuration", "unverified-selector",
  "changed-selector", "unknown-configured-leaf", "wrong-configured-leaf", "missing-handshake",
  "unbound-handshake", "stale-handshake", "ambiguous-handshake", "handshake-not-fresh", "unverified-member",
  "unverified-trust", "unknown-served-leaf", "wrong-served-leaf", "verified",
];

/** An evaluated path in request order. */
export interface TLSSelectionVerification {
  readonly path: TLSServingPath;
  readonly status: TLSSelectionStatus;
}

/** Owned evidence reconciliation report. A held rollout has `complete: false`. */
export interface TLSRolloutVerification {
  readonly generation: string;
  readonly reviewedScopeRevision: string;
  readonly observedScopeRevision: string;
  readonly evaluatedAt: bigint;
  readonly complete: boolean;
  readonly scopeHolds: readonly TLSScopeHold[];
  readonly selections: readonly TLSSelectionVerification[];
}

export interface RawTLSRolloutVerification extends Omit<TLSRolloutVerification, "scopeHolds" | "selections"> {
  readonly scopeHolds: readonly number[];
  readonly selections: readonly {
    readonly path: Omit<TLSServingPath, "selector"> & { readonly selector: number };
    readonly status: number;
  }[];
}

export interface RawTLSHandshakeProof extends Omit<TLSHandshakeProof, "path"> {
  readonly path: Omit<TLSServingPath, "selector"> & { readonly selector: number };
}

/** @internal Decode an owned native serving receipt. */
export function decodeTLSHandshakeProof(raw: RawTLSHandshakeProof): TLSHandshakeProof {
  return Object.freeze({
    ...raw,
    path: Object.freeze({ ...raw.path, selector: fromNative(selectors, raw.path.selector) }),
    leaf: raw.leaf ? Object.freeze(raw.leaf) : null,
  });
}

function fromNative<T>(values: readonly T[], code: number): T {
  const value = values[code - 1];
  if (value === undefined) throw new RangeError(`unknown native TLS rollout code ${code}`);
  return value;
}

/** @internal The native and browser decoders supply fresh, owned rows. */
export function freezeTLSRollout(report: TLSRolloutVerification): TLSRolloutVerification {
  for (const row of report.selections) {
    Object.freeze(row.path);
    Object.freeze(row);
  }
  Object.freeze(report.scopeHolds);
  Object.freeze(report.selections);
  return Object.freeze(report);
}

/**
 * Reconcile configured and independently observed served certificate evidence without I/O.
 * Timestamps use whole Unix seconds as `bigint`. All results own their data.
 */
export function verifyTLSRollout(
  rollout: TLSRollout,
  inventory: TLSConfiguredInventory,
  proofs: readonly TLSHandshakeProof[],
  now: bigint,
): TLSRolloutVerification {
  const raw = unwrap(native().verifyTLSRollout(rollout, inventory, proofs, now));
  return freezeTLSRollout({
    ...raw,
    scopeHolds: raw.scopeHolds.map(code => fromNative(scopeHolds, code)),
    selections: raw.selections.map(({ path, status }) => ({
      path: { ...path, selector: fromNative(selectors, path.selector) },
      status: fromNative(selectionStatuses, status),
    })),
  });
}

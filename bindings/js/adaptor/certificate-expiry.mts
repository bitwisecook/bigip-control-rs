// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { native, unwrap } from "./call.mjs";
import { argumentError } from "./errors.mjs";
import type { RawCertificateTimestamp } from "./host.mjs";
import { keyFrom } from "./key.mjs";
import type { Key } from "./key.mjs";
import { nativeView, View } from "./view.mjs";

/** Why a source could not supply a file expiry. */
export type CertificateExpiryState = "presence-unknown" | "unread" | "missing" | "invalid" | "out-of-range" | "unavailable";

/** A source reason for unread values or unknown presence. */
export type CertificateUnreadReason = "not-requested" | "not-visible" | "truncated" | "unsupported" | "failed";

// The order is the enum defined by the C ABI, with zero and expires reserved.
const states: readonly (CertificateExpiryState | null)[] = [
  null, null, "presence-unknown", "unread", "missing", "invalid", "out-of-range", "unavailable",
];
const reasons: readonly (CertificateUnreadReason | null)[] = [
  null, "not-requested", "not-visible", "truncated", "unsupported", "failed",
];

/** A configured certificate file with an exact time or a typed unavailable result. */
export type CertificateFileExpiry = { readonly key: Key } & (
  | { readonly state: "expires"; readonly expiresUnixNs: bigint }
  | {
    readonly state: CertificateExpiryState;
    readonly unreadReason: CertificateUnreadReason | null;
    readonly detail: string | null;
  }
);

/** The source diagnostic for a refused certificate file read. */
export interface CertificateInventoryRefusal {
  readonly class: string;
  readonly code: string;
  readonly message: string;
}

/** Certificate file evidence from one loaded view. */
export interface CertificateExpiryInventory {
  readonly authority: string;
  /** Oldest answer time as signed Unix nanoseconds, when recorded. */
  readonly readAtUnixNs: bigint | null;
  /** Whether the kind was read across all partitions without a refusal. */
  readonly complete: boolean;
  readonly refusal: CertificateInventoryRefusal | null;
  readonly files: readonly CertificateFileExpiry[];
}

function unixNs([seconds, nanoseconds]: RawCertificateTimestamp): bigint {
  return seconds * 1_000_000_000n + BigInt(nanoseconds);
}

/**
 * Projects configured certificate file expiry from a loaded Node.js view without I/O.
 * For coverage across all partitions, load the certificate file kind with whole scope.
 * The result owns its keys and timestamps and is independent of the source's lifetime.
 */
export function certificateExpiryInventory(view: View): CertificateExpiryInventory {
  const handle = view instanceof View ? nativeView(view) : null;
  if (handle === null) throw argumentError("expected a loaded native view for certificate expiry");
  const raw = unwrap(native().viewCertificateExpiry(handle));
  const files = raw.files.map((file): CertificateFileExpiry => {
    const key = keyFrom(file.key);
    if (file.expires !== null) return Object.freeze({ key, state: "expires", expiresUnixNs: unixNs(file.expires) });
    return Object.freeze({
      key,
      state: states[file.state] ?? "unavailable",
      unreadReason: reasons[file.reason] ?? null,
      detail: file.detail,
    });
  });
  return Object.freeze({
    authority: raw.authority,
    readAtUnixNs: raw.readAt === null ? null : unixNs(raw.readAt),
    complete: raw.complete,
    refusal: raw.refusal === null ? null : Object.freeze(raw.refusal),
    files: Object.freeze(files),
  });
}

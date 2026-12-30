// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { CertificateExpiryInventory, CertificateFileExpiry } from "./adaptor/certificate-expiry.mjs";
import { keyFrom } from "./adaptor/key.mjs";
import type { KeyRecord } from "./adaptor/key.mjs";

type ExpiryWire = Omit<CertificateExpiryInventory, "readAtUnixNs" | "files"> & {
  readonly readAtUnixNs: string | null;
  readonly files: readonly ({ readonly key: KeyRecord } & (
    | { readonly state: "expires"; readonly expiresUnixNs: string }
    | Omit<Exclude<CertificateFileExpiry, { state: "expires" }>, "key">
  ))[];
};

/**
 * Copies configured certificate file expiry from a retained Wasm view or projected inventory snapshot.
 *
 * The result owns its keys and exact signed Unix nanoseconds and survives freeing
 * the native view. The projection makes no requests. Whole-kind coverage and each
 * file's expiry are independent. Verify the served leaf with fresh TLS evidence.
 */
export function certificateExpiryInventory(view: { certificateExpiryInventory(): string }): CertificateExpiryInventory {
  const raw = JSON.parse(view.certificateExpiryInventory()) as ExpiryWire;
  const files = raw.files.map((file): CertificateFileExpiry => {
    const key = keyFrom(file.key);
    if (file.state === "expires") return Object.freeze({ key, state: file.state, expiresUnixNs: BigInt(file.expiresUnixNs) });
    return Object.freeze({ key, state: file.state, unreadReason: file.unreadReason, detail: file.detail });
  });
  return Object.freeze({
    authority: raw.authority,
    readAtUnixNs: raw.readAtUnixNs === null ? null : BigInt(raw.readAtUnixNs),
    complete: raw.complete,
    refusal: raw.refusal === null ? null : Object.freeze(raw.refusal),
    files: Object.freeze(files),
  });
}

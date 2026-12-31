// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { makeError } from "./adaptor/errors.mjs";
import { copyCertificateFindings, copySslProfileFindings } from "./adaptor/tls-findings-types.mjs";
import type { CertificateFinding, CertificateFindings, SslProfileFinding } from "./adaptor/tls-findings-types.mjs";

type CertificateWire = Omit<CertificateFindings, "certificates"> & {
  readonly certificates: readonly (Omit<CertificateFinding, "expiresUnixNs"> & { readonly expiresUnixNs: string })[];
};

/** Copies configured certificates and unread files from a retained Wasm view or projected inventory. */
export function certificateFindings(view: { certificateFindings(): string }): CertificateFindings {
  return copyCertificateFindings(JSON.parse(view.certificateFindings()) as CertificateWire,
    row => BigInt(row.expiresUnixNs));
}

/** Copies SSL profile settings resolved from a retained Wasm view or projected inventory. */
export function sslProfileFindings(view: { sslProfileFindings(): string }): readonly SslProfileFinding[] {
  let text: string;
  try {
    text = view.sslProfileFindings();
  } catch (error) {
    if (typeof error !== "string") throw error;
    throw makeError({ record: JSON.parse(error) });
  }
  return copySslProfileFindings(JSON.parse(text) as readonly SslProfileFinding[]);
}

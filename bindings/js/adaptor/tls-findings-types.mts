// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/** One readable configured certificate, with its one-based bundle position. */
export interface CertificateFinding {
  readonly path: string;
  readonly position: number;
  readonly subject: string;
  readonly issuer: string;
  readonly expiresUnixNs: bigint;
  readonly key: {
    readonly algorithm: string;
    readonly bits: number;
    readonly curve: string | null;
  };
}

/** A named certificate file without per-certificate details. */
export interface UnreadCertificateFile {
  readonly path: string;
  readonly reason: string;
}

/** Configured certificate details and named files without readable detail. */
export interface CertificateFindings {
  readonly certificates: readonly CertificateFinding[];
  readonly unread: readonly UnreadCertificateFile[];
}

/** Resolved cipher suite expression or a qualified cipher group path. */
export type SslCipherSetting = {
  readonly kind: "suites" | "group";
  readonly value: string;
};

/** Effective settings resolved for one client or server SSL profile. */
export interface SslProfileFinding {
  readonly path: string;
  readonly side: "clientside" | "serverside";
  readonly ciphers: SslCipherSetting | null;
  /** A known empty array means no group. Null means unresolved. */
  readonly postQuantumGroups: readonly string[] | null;
}

export function copyCertificateFindings<T>(
  raw: {
    readonly certificates: readonly (Omit<CertificateFinding, "expiresUnixNs"> & T)[];
    readonly unread: readonly UnreadCertificateFile[];
  },
  convert: (row: Omit<CertificateFinding, "expiresUnixNs"> & T) => bigint,
): CertificateFindings {
  const certificates = raw.certificates.map(row => Object.freeze({
    path: row.path, position: row.position, subject: row.subject, issuer: row.issuer,
    expiresUnixNs: convert(row), key: Object.freeze({ ...row.key }),
  }));
  return Object.freeze({
    certificates: Object.freeze(certificates),
    unread: Object.freeze(raw.unread.map(file => Object.freeze({ ...file }))),
  });
}

export function copySslProfileFindings(profiles: readonly SslProfileFinding[]): readonly SslProfileFinding[] {
  return Object.freeze(profiles.map(profile => Object.freeze({
    path: profile.path, side: profile.side,
    ciphers: profile.ciphers === null ? null : Object.freeze({ ...profile.ciphers }),
    postQuantumGroups: profile.postQuantumGroups === null ? null : Object.freeze([...profile.postQuantumGroups]),
  })));
}

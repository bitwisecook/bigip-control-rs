// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// Owned readable certificates and present files without per-certificate facts.
public struct CertificateFindings: Sendable, Hashable {
    /// Public key metadata reported for a certificate.
    public struct PublicKey: Sendable, Hashable {
        public let algorithm: String
        public let bits: UInt32
        public let curve: String?
    }

    /// A certificate at a one-based position in a configured file.
    public struct Certificate: Sendable, Hashable {
        public let path: String
        public let position: Int
        public let subject: String
        public let issuer: String
        public let expires: CertificateExpiryInventory.Timestamp
        public let key: PublicKey
    }

    /// A named file without readable per-certificate facts.
    public struct Unread: Sendable, Hashable {
        public let path: String
        public let reason: String
    }

    public let certificates: [Certificate]
    public let unread: [Unread]

    fileprivate init(borrowing report: OpaquePointer) throws(BigipError) {
        var certificates: [Certificate] = []
        let count = bigip_certificate_findings_count(report)
        certificates.reserveCapacity(count)
        for index in 0..<count {
            var row = bigip_certificate_finding()
            guard bigip_certificate_findings_at(report, index, &row),
                  let path = text(row.path), let subject = text(row.subject),
                  let issuer = text(row.issuer), let algorithm = text(row.key_algorithm) else {
                throw invalidTLSFinding("the certificate projection did not supply the row")
            }
            certificates.append(Certificate(
                path: path, position: row.position, subject: subject, issuer: issuer,
                expires: .init(row.expires),
                key: PublicKey(algorithm: algorithm, bits: row.key_bits, curve: text(row.key_curve))))
        }

        var unread: [Unread] = []
        let unreadCount = bigip_certificate_findings_unread_count(report)
        unread.reserveCapacity(unreadCount)
        for index in 0..<unreadCount {
            var row = bigip_certificate_unread()
            guard bigip_certificate_findings_unread_at(report, index, &row),
                  let path = text(row.path), let reason = text(row.reason) else {
                throw invalidTLSFinding("the certificate projection did not supply the unread file")
            }
            unread.append(Unread(path: path, reason: reason))
        }
        self.certificates = certificates
        self.unread = unread
    }
}

/// Effective client or server SSL profile settings from a loaded view.
public struct SSLProfileFinding: Sendable, Hashable {
    public enum Side: Sendable, Hashable {
        case clientside
        case serverside
    }

    public enum CipherSelection: Sendable, Hashable {
        case suites(String)
        case group(String)
    }

    public let path: String
    public let side: Side
    public let ciphers: CipherSelection?
    /// A nil list is unresolved. A known empty list means no group is usable.
    public let postQuantumGroups: [String]?

    fileprivate init(borrowing report: OpaquePointer, index: Int) throws(BigipError) {
        var row = bigip_ssl_profile_finding()
        guard bigip_ssl_profile_findings_at(report, index, &row), let path = text(row.path) else {
            throw invalidTLSFinding("the SSL profile projection did not supply the row")
        }
        self.path = path
        switch row.side {
        case BIGIP_SSL_CLIENTSIDE.rawValue: side = .clientside
        case BIGIP_SSL_SERVERSIDE.rawValue: side = .serverside
        default: throw invalidTLSFinding("unknown native SSL profile side")
        }
        switch (row.cipher_kind, text(row.ciphers)) {
        case (BIGIP_SSL_CIPHERS_UNKNOWN.rawValue, nil): ciphers = nil
        case (BIGIP_SSL_CIPHER_SUITES.rawValue, let value?): ciphers = .suites(value)
        case (BIGIP_SSL_CIPHER_GROUP.rawValue, let value?): ciphers = .group(value)
        default: throw invalidTLSFinding("invalid native SSL cipher selection")
        }
        if row.post_quantum_known {
            var groups: [String] = []
            groups.reserveCapacity(row.post_quantum_count)
            for group in 0..<row.post_quantum_count {
                guard let name = text(bigip_ssl_profile_findings_group(report, index, group)) else {
                    throw invalidTLSFinding("the SSL profile projection did not supply the group")
                }
                groups.append(name)
            }
            postQuantumGroups = groups
        } else {
            postQuantumGroups = nil
        }
    }
}

private func invalidTLSFinding(_ message: String) -> BigipError {
    .internal(ErrorDetail(code: "bigip.protocol.internal", errorClass: "internal", message: message))
}

extension View {
    /// Project readable certificates and unread files without I/O.
    ///
    /// Coverage belongs to the source view. tmsh can give only the first entry of a bundle.
    public func certificateFindings() throws(BigipError) -> CertificateFindings {
        let handle = native.handle
        let report = try withExtendedLifetime(handle) { () throws(BigipError) in
            try make { bigip_view_certificate_findings(handle.pointer, $0, $1) }
        }
        defer { bigip_certificate_findings_free(report) }
        return try CertificateFindings(borrowing: report)
    }

    /// Resolve SSL profiles from the view without I/O. Include profile parents
    /// and any custom cipher group rules when loading the view.
    public func sslProfileFindings() throws(BigipError) -> [SSLProfileFinding] {
        let handle = native.handle
        let report = try withExtendedLifetime(handle) { () throws(BigipError) in
            try make { bigip_view_ssl_profile_findings(handle.pointer, $0, $1) }
        }
        defer { bigip_ssl_profile_findings_free(report) }
        let count = bigip_ssl_profile_findings_count(report)
        var profiles: [SSLProfileFinding] = []
        profiles.reserveCapacity(count)
        for index in 0..<count {
            profiles.append(try SSLProfileFinding(borrowing: report, index: index))
        }
        return profiles
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip
import Foundation

/// A verified handshake directly to a serving TLS listener.
public enum TLSHandshake {
    /// Whether to send the verification name in the TLS SNI extension.
    public enum SNI: Sendable, Hashable {
        case send
        case omit

        package var native: UInt32 {
            switch self {
            case .send: BIGIP_TLS_SNI_SEND.rawValue
            case .omit: BIGIP_TLS_SNI_OMIT.rawValue
            }
        }
    }

    /// The exact connection start time. Seconds round down for a negative fractional value.
    public struct StartTime: Sendable, Hashable {
        public let unixSeconds: Int64
        public let nanoseconds: UInt32
    }

    /// The owned evidence from a fresh handshake that verified the name and chain.
    public struct Observation: Sendable, Hashable {
        public let endpoint: String
        public let verifiedName: String
        public let sni: SNI
        public let startedAt: StartTime
        /// The SHA-256 fingerprint of the trusted CA root set.
        public let trustRootsSHA256: Data
        /// The peer leaf certificate in DER form.
        public let leafDER: Data
    }

    /// Open one connection to a literal IPv4 or bracketed IPv6 address and port.
    ///
    /// Both SNI modes verify the DNS name against the explicit PEM trust roots.
    /// The timeout rounds down to whole milliseconds and must be at least one
    /// millisecond. The probe sends no application data.
    ///
    /// The handshake runs off the cooperative executor. Once started, it runs
    /// until it completes or its deadline expires. Identify the physical serving
    /// member independently when several appliances share the address.
    public static func probe(
        _ endpoint: String, verificationName: String, sni: SNI, caPEM: Data, timeout: Duration
    ) async throws -> Observation {
        let milliseconds = try validatedTimeout(endpoint, verificationName: verificationName, timeout: timeout)
        return try await offThePool {
            try perform(endpoint, verificationName: verificationName, sni: sni, caPEM: caPEM, timeout: milliseconds)
        }
    }

    package static func validatedTimeout(
        _ endpoint: String, verificationName: String, timeout: Duration
    ) throws(BigipError) -> UInt64 {
        guard !endpoint.utf8.contains(0), !verificationName.utf8.contains(0) else {
            throw BigipError.argument("the TLS endpoint and verification name cannot contain NUL")
        }
        let (seconds, attoseconds) = timeout.components
        guard seconds >= 0, attoseconds >= 0 else {
            throw BigipError.argument("the TLS timeout must be at least one millisecond")
        }
        let (whole, overflow) = UInt64(seconds).multipliedReportingOverflow(by: 1000)
        let (milliseconds, fractionOverflow) = whole.addingReportingOverflow(UInt64(attoseconds) / 1_000_000_000_000_000)
        guard !overflow, !fractionOverflow, milliseconds > 0 else {
            throw BigipError.argument("the TLS timeout is out of range")
        }
        return milliseconds
    }

    private static func perform(
        _ endpoint: String, verificationName: String, sni: SNI, caPEM: Data, timeout: UInt64
    ) throws(BigipError) -> Observation {
        let handle = try caPEM.withUnsafeBytes { buffer in
            Result { () throws(BigipError) in
                let roots = bigip_bytes(data: buffer.bindMemory(to: UInt8.self).baseAddress, length: buffer.count)
                return try make {
                    bigip_tls_probe_handshake(endpoint, verificationName, sni.native, roots, timeout, $0, $1)
                }
            }
        }.get()
        defer { bigip_tls_handshake_free(handle) }

        var observed = bigip_tls_handshake_summary()
        guard bigip_tls_handshake_get_summary(handle, &observed) else {
            throw missingEvidence()
        }
        return try copy(observed, sni: sni)
    }

    package static func copy(_ observed: bigip_tls_handshake_summary, sni: SNI) throws(BigipError) -> Observation {
        guard let address = text(observed.endpoint), let name = text(observed.verified_name),
              observed.sni == sni.native,
              observed.trust_roots_sha256.length == 32, let digest = observed.trust_roots_sha256.data,
              observed.leaf_der.length > 0, let leaf = observed.leaf_der.data else {
            throw missingEvidence()
        }
        return Observation(endpoint: address, verifiedName: name, sni: sni,
                           startedAt: StartTime(unixSeconds: observed.started_at.seconds,
                                                nanoseconds: observed.started_at.nanoseconds),
                           trustRootsSHA256: Data(bytes: digest, count: observed.trust_roots_sha256.length),
                           leafDER: Data(bytes: leaf, count: observed.leaf_der.length))
    }

    static func missingEvidence() -> BigipError {
        .internal(ErrorDetail(code: "bigip.swift.tls-handshake", errorClass: "internal",
                              message: "the native handshake did not supply the expected evidence"))
    }
}

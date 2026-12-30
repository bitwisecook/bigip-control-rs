// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip
import Foundation

/// Collects application HTTP evidence from an enrolled native socket.
public enum HTTPProbe {
    /// The exact response protocol. The probe never tries a different protocol.
    public enum WireProtocol: UInt32, Sendable, Hashable {
        case http10 = 1
        case http11 = 2
        case http2 = 3
        case http3 = 4
    }

    /// The permitted methods for collecting response headers.
    public enum Method: UInt32, Sendable, Hashable {
        case head = 1
        case get = 2
    }

    /// A literal socket address with a nonzero port and optional IPv6 interface scope.
    public struct SocketAddress: Sendable, Hashable, LosslessStringConvertible {
        public let ip: IPAddress
        public let port: UInt16
        public let scopeID: UInt32

        /// Creates a socket address from an IP address and port.
        public init?(ip: IPAddress, port: UInt16, scopeID: UInt32 = 0) {
            guard port != 0, ip.isIPv6 || scopeID == 0 else { return nil }
            self.ip = ip
            self.port = port
            self.scopeID = scopeID
        }

        /// Reads an IPv4 or bracketed IPv6 address with port, without a DNS lookup.
        public init?(_ description: String) {
            guard let separator = description.lastIndex(of: ":"),
                  let port = UInt16(description[description.index(after: separator)...]) else { return nil }
            let host = description[..<separator]
            if host.hasPrefix("["), host.hasSuffix("]") {
                let bracketed = host.dropFirst().dropLast()
                let parts = bracketed.split(separator: "%", maxSplits: 1, omittingEmptySubsequences: false)
                guard let address = parts.first, let ip = IPAddress(String(address)), ip.isIPv6 else { return nil }
                let scope: UInt32
                if parts.count == 2 {
                    guard let parsed = UInt32(parts[1]) else { return nil }
                    scope = parsed
                } else {
                    scope = 0
                }
                self.init(ip: ip, port: port, scopeID: scope)
            } else {
                guard let ip = IPAddress(String(host)), !ip.isIPv6 else { return nil }
                self.init(ip: ip, port: port)
            }
        }

        /// The native socket spelling, including the numeric scope when present.
        public var description: String {
            guard ip.isIPv6 else { return "\(ip):\(port)" }
            let scope = scopeID == 0 ? "" : "%\(scopeID)"
            return "[\(ip)\(scope)]:\(port)"
        }
    }

    /// The trust policy applied on the serving socket.
    public enum Trust: Sendable, Hashable {
        case plain
        /// Verify the authority with public Web PKI roots or an exclusive PEM bundle and optional DER fingerprint.
        case tls(caPEM: Data? = nil, leafSHA256: Data? = nil)
    }

    /// One reviewed application request.
    public struct Request: Sendable, Hashable {
        public let endpoint: SocketAddress
        public let authority: String
        public let vantage: String
        public let scopeRevision: String
        public let resource: String
        public let httpHost: String?
        public let wireProtocol: WireProtocol
        public let method: Method
        public let trust: Trust
        public let timeout: Duration

        /// Describes one pinned HTTP request with an origin-form resource and an optional HTTP/1.x Host override.
        public init(
            endpoint: SocketAddress, authority: String, vantage: String, scopeRevision: String,
            resource: String = "/", httpHost: String? = nil, wireProtocol: WireProtocol = .http11,
            method: Method = .head, trust: Trust = .tls(), timeout: Duration = .seconds(5)
        ) {
            self.endpoint = endpoint
            self.authority = authority
            self.vantage = vantage
            self.scopeRevision = scopeRevision
            self.resource = resource
            self.httpHost = httpHost
            self.wireProtocol = wireProtocol
            self.method = method
            self.trust = trust
            self.timeout = timeout
        }
    }

    /// Verified certificate evidence from the response socket.
    public struct VerifiedTrust: Sendable, Hashable {
        public let name: String
        public let leafSHA256: Data
        /// The explicit root-set fingerprint, or nil for public Web PKI roots.
        public let rootsSHA256: Data?
    }

    /// A retained response header. Duplicate fields remain separate.
    public struct Header: Sendable, Hashable {
        public let name: String
        public let value: String
    }

    /// Exact Unix start time. Seconds round down for a negative fractional value.
    public struct StartTime: Sendable, Hashable {
        public let unixSeconds: Int64
        public let nanoseconds: UInt32
    }

    /// Independently owned evidence from one HTTP response.
    public struct Evidence: Sendable, Hashable {
        public let endpoint: SocketAddress
        public let authority: String
        public let vantage: String
        public let scopeRevision: String
        public let resource: String
        public let httpHost: String?
        public let peer: SocketAddress
        public let local: SocketAddress?
        public let startedAt: StartTime
        public let headersElapsed: Duration
        public let requestedProtocol: WireProtocol
        public let observedProtocol: WireProtocol
        public let method: Method
        /// Nil for cleartext.
        public let verified: VerifiedTrust?
        public let status: UInt16
        public let headers: [Header]
    }

    /// Collects complete response headers using one native socket.
    ///
    /// The connection runs off the cooperative executor. Cancellation before admission
    /// prevents dispatch. An admitted native probe retains its deadline, and a cancelled
    /// task receives no evidence. Redirects and HTTP error statuses are observations.
    public static func observe(_ request: Request) async throws -> Evidence {
        let result = try await offThePool {
            Result { () throws(BigipError) in try observeBlocking(request) }
        }
        try Task.checkCancellation()
        return try result.get()
    }

    /// Collects header evidence synchronously on the calling thread.
    ///
    /// The caller must own a blocking thread. The probe never retries, follows
    /// redirects, changes protocol, or reads the response body.
    public static func observeBlocking(_ request: Request) throws(BigipError) -> Evidence {
        let arena = Arena()
        let timeout = try milliseconds(request.timeout)
        let (mode, roots, leaf) = try trustBytes(request.trust, arena: arena)
        var input = bigip_http_probe_request(
            vantage: try inputBytes(request.vantage, limit: 1024, arena: arena),
            scope_revision: try inputBytes(request.scopeRevision, limit: 1024, arena: arena),
            endpoint: arena.bytes(Array(request.endpoint.description.utf8)),
            authority: try inputBytes(request.authority, limit: 260, arena: arena),
            resource: try inputBytes(request.resource, limit: 1024, arena: arena),
            http_host: try inputBytes(request.httpHost ?? "", limit: 260, arena: arena),
            ca_pem: roots, leaf_sha256: leaf, timeout_ms: timeout,
            protocol: request.wireProtocol.rawValue, method: request.method.rawValue, trust: mode
        )
        let handle = try withExtendedLifetime(arena) { () throws(BigipError) in
            try make { bigip_http_probe_observe(&input, $0, $1) }
        }
        defer { bigip_http_probe_free(handle) }
        return try copy(handle)
    }

    private static func milliseconds(_ timeout: Duration) throws(BigipError) -> UInt64 {
        let (seconds, attoseconds) = timeout.components
        guard seconds >= 0, attoseconds >= 0 else {
            throw BigipError.argument("the HTTP probe timeout must be at least one millisecond")
        }
        let (whole, overflow) = UInt64(seconds).multipliedReportingOverflow(by: 1000)
        let (total, fractionOverflow) = whole.addingReportingOverflow(UInt64(attoseconds) / 1_000_000_000_000_000)
        guard !overflow, !fractionOverflow, total > 0 else {
            throw BigipError.argument("the HTTP probe timeout is out of range")
        }
        return total
    }

    private static func inputBytes(_ value: String, limit: Int, arena: Arena) throws(BigipError) -> bigip_bytes {
        guard value.utf8.count <= limit, !value.utf8.contains(0) else {
            throw BigipError.argument("HTTP probe text exceeds its byte limit or contains NUL")
        }
        return arena.bytes(Array(value.utf8))
    }

    private static func trustBytes(
        _ trust: Trust, arena: Arena
    ) throws(BigipError) -> (UInt32, bigip_bytes, bigip_bytes) {
        switch trust {
        case .plain:
            return (BIGIP_HTTP_PROBE_PLAIN.rawValue, bigip_bytes(), bigip_bytes())
        case .tls(let roots, let leaf):
            if let roots, roots.isEmpty || roots.count > 64 * 1024 {
                throw BigipError.argument("the explicit HTTP probe roots must be between 1 and 65536 bytes")
            }
            if let leaf, leaf.count != 32 {
                throw BigipError.argument("the HTTP probe leaf fingerprint must have 32 bytes")
            }
            return (
                BIGIP_HTTP_PROBE_TLS.rawValue, arena.bytes(roots.map { Array($0) } ?? []),
                arena.bytes(leaf.map { Array($0) } ?? [])
            )
        }
    }

    private static func textOf(_ bytes: bigip_bytes) throws(BigipError) -> String {
        if bytes.length == 0 { return "" }
        guard let data = bytes.data else { throw missingEvidence() }
        return String(decoding: UnsafeBufferPointer(start: data, count: bytes.length), as: UTF8.self)
    }

    private static func address(_ bytes: bigip_bytes) throws(BigipError) -> SocketAddress {
        guard let address = try SocketAddress(textOf(bytes)) else { throw missingEvidence() }
        return address
    }

    private static func fingerprint(_ bytes: bigip_bytes) throws(BigipError) -> Data {
        guard bytes.length == 32, let data = bytes.data else { throw missingEvidence() }
        return Data(bytes: data, count: bytes.length)
    }

    private static func verified(_ value: bigip_http_probe_summary) throws(BigipError) -> VerifiedTrust? {
        switch value.trust {
        case BIGIP_HTTP_PROBE_PLAIN.rawValue:
            return nil
        case BIGIP_HTTP_PROBE_TLS.rawValue:
            return try VerifiedTrust(
                name: textOf(value.verified_name), leafSHA256: fingerprint(value.leaf_sha256),
                rootsSHA256: value.roots_sha256.length == 0 ? nil : fingerprint(value.roots_sha256)
            )
        default:
            throw missingEvidence()
        }
    }

    private static func copy(_ handle: OpaquePointer) throws(BigipError) -> Evidence {
        var value = bigip_http_probe_summary()
        guard bigip_http_probe_get_summary(handle, &value),
              let requested = WireProtocol(rawValue: value.requested_protocol),
              let observed = WireProtocol(rawValue: value.observed_protocol),
              let method = Method(rawValue: value.method),
              let elapsed = Int64(exactly: value.headers_elapsed_seconds) else {
            throw missingEvidence()
        }
        let count = bigip_http_probe_header_count(handle)
        var headers: [Header] = []
        headers.reserveCapacity(count)
        for index in 0..<count {
            var name = bigip_bytes()
            var content = bigip_bytes()
            guard bigip_http_probe_get_header(handle, index, &name, &content) else {
                throw missingEvidence()
            }
            headers.append(try Header(name: textOf(name), value: textOf(content)))
        }
        return try Evidence(
            endpoint: address(value.endpoint), authority: textOf(value.authority), vantage: textOf(value.vantage),
            scopeRevision: textOf(value.scope_revision), resource: textOf(value.resource),
            httpHost: value.http_host.length == 0 ? nil : textOf(value.http_host),
            peer: address(value.peer), local: value.local.length == 0 ? nil : address(value.local),
            startedAt: StartTime(unixSeconds: value.started_at.seconds, nanoseconds: value.started_at.nanoseconds),
            headersElapsed: .seconds(elapsed) + .nanoseconds(value.headers_elapsed_nanoseconds),
            requestedProtocol: requested, observedProtocol: observed, method: method, verified: verified(value),
            status: value.status, headers: headers
        )
    }

    private static func missingEvidence() -> BigipError {
        .internal(ErrorDetail(code: "bigip.swift.http-probe", errorClass: "internal",
                              message: "the native HTTP probe did not supply the expected evidence"))
    }
}

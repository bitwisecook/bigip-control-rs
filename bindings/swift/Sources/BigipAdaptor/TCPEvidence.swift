// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipDriver
import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// An exact client-side TCP lookup on a reviewed physical appliance.
public enum TCPEvidence {
    /// The enrolled physical member and its reviewed running software.
    public struct Identity: Sendable, Hashable {
        public let member: String
        public let version: String
        public let build: String

        public init(member: String, version: String, build: String) {
            self.member = member
            self.version = version
            self.build = build
        }
    }

    /// The client and listener endpoints. Lookups require literal IP addresses, ports and explicit route domains.
    public struct Tuple: Sendable, Hashable {
        public let client: Endpoint
        public let listener: Endpoint

        public init(client: Endpoint, listener: Endpoint) {
            self.client = client
            self.listener = listener
        }
    }

    /// The approved floating group, local CM device and complete peer list.
    public struct Owner: Sendable, Hashable {
        public let group: String
        public let local: String
        public let members: [String]

        public init(group: String, local: String, members: [String]) {
            self.group = group
            self.local = local
            self.members = members
        }
    }

    /// The checks required on both sides of the lookup.
    public enum Scope: Sendable, Hashable {
        case exact
        case owner(Owner)
        case localListener(virtualServer: String, virtualAddress: String)
        case floatingListener(virtualServer: String, virtualAddress: String, owner: Owner)
    }

    /// One matching connection. The server-side source and origin may each be unobserved.
    public struct Row: Sendable, Hashable {
        public let clientSide: Tuple
        public let translatedSource: Endpoint?
        public let origin: Endpoint?
    }

    /// The result from a complete exact lookup.
    public enum Match: Sendable, Hashable {
        case absent
        case unique(Row)
        case ambiguous(count: Int)
    }

    /// The wall time immediately before dispatch. Negative fractional values round seconds down.
    public struct Timestamp: Sendable, Hashable {
        public let unixSeconds: Int64
        public let nanoseconds: UInt32
    }

    /// Owned evidence copied from the native sample.
    public struct Sample: Sendable, Hashable {
        public let device: Identity
        public let query: Tuple
        public let observedAt: Timestamp
        public let match: Match
    }

    /// One reviewed TLS connection and the route domain for its native listener match.
    public struct TLSProbe: Sendable, Hashable {
        public let endpoint: String
        public let verificationName: String
        public let sni: TLSHandshake.SNI
        public let caPEM: Data
        public let routeDomain: UInt32
        public let timeout: Duration
        /// Optional 32-byte SHA-256 digest of the expected serving leaf.
        public let leafSHA256: Data?

        public init(
            endpoint: String, verificationName: String, sni: TLSHandshake.SNI,
            caPEM: Data, routeDomain: UInt32, timeout: Duration, leafSHA256: Data? = nil
        ) {
            self.endpoint = endpoint
            self.verificationName = verificationName
            self.sni = sni
            self.caPEM = caPEM
            self.routeDomain = routeDomain
            self.timeout = timeout
            self.leafSHA256 = leafSHA256
        }
    }

    /// The verified handshake, actual socket addresses and unique TCP row, owned after closure.
    public struct TLSListenerObservation: Sendable, Hashable {
        public let handshake: TLSHandshake.Observation
        public let local: TLSHandshake.SocketAddress
        public let peer: TLSHandshake.SocketAddress
        public let sample: Sample
    }

    fileprivate static func timeoutMilliseconds(_ timeout: Duration?) throws(BigipError) -> UInt32 {
        guard let timeout else { return 0 }
        let (seconds, attoseconds) = timeout.components
        guard seconds >= 0, seconds <= Int64(UInt32.max) / 1000, attoseconds >= 0,
              let value = UInt32(exactly: seconds * 1000 + attoseconds / 1_000_000_000_000_000),
              value > 0 else {
            throw .argument("the TCP evidence timeout must fit a positive UInt32 number of milliseconds")
        }
        return value
    }

    fileprivate static func cString(_ value: String, in arena: Arena) throws(BigipError) -> UnsafePointer<CChar> {
        guard !value.utf8.contains(0) else {
            throw .argument("TCP evidence identity and names cannot contain NUL")
        }
        return arena.cString(value)
    }

    fileprivate static func encode(_ identity: Identity, in arena: Arena) throws(BigipError) -> bigip_tcp_identity {
        bigip_tcp_identity(
            member: try cString(identity.member, in: arena),
            version: try cString(identity.version, in: arena),
            build: try cString(identity.build, in: arena))
    }

    fileprivate static func encode(_ endpoint: Endpoint, in arena: Arena) throws(BigipError) -> bigip_tcp_endpoint {
        guard case .ip(let ip) = endpoint.host, endpoint.folder == nil,
              let routeDomain = endpoint.routeDomain, let port = endpoint.port, port > 0 else {
            throw .argument("the TCP endpoint requires a literal unqualified IP address, port and explicit route domain")
        }
        return bigip_tcp_endpoint(
            address: arena.cString(ip.description), route_domain: routeDomain, port: port, has_route_domain: true)
    }

    fileprivate static func decode(_ sample: OpaquePointer) throws(BigipError) -> Sample {
        var summary = bigip_tcp_sample_summary()
        guard bigip_tcp_sample_get_summary(sample, &summary),
              let member = text(summary.device.member), let version = text(summary.device.version),
              let build = text(summary.device.build), summary.observed_at.nanoseconds < 1_000_000_000 else {
            throw invalidSample
        }
        let result: Match
        switch summary.match {
        case BIGIP_TCP_MATCH_ABSENT.rawValue where summary.count == 0:
            result = .absent
        case BIGIP_TCP_MATCH_UNIQUE.rawValue where summary.count == 1:
            var row = bigip_tcp_connection_row()
            guard bigip_tcp_sample_get_row(sample, &row) else { throw invalidSample }
            result = .unique(Row(
                clientSide: try decode(row.client_side), translatedSource: try decode(row.translated_source),
                origin: try decode(row.origin)))
        case BIGIP_TCP_MATCH_AMBIGUOUS.rawValue where summary.count > 1:
            result = .ambiguous(count: summary.count)
        default:
            throw invalidSample
        }
        return Sample(
            device: Identity(member: member, version: version, build: build), query: try decode(summary.query),
            observedAt: Timestamp(unixSeconds: summary.observed_at.seconds, nanoseconds: summary.observed_at.nanoseconds),
            match: result)
    }

    private static func decode(_ tuple: bigip_tcp_tuple) throws(BigipError) -> Tuple {
        guard let client = try decode(tuple.client), let listener = try decode(tuple.listener) else {
            throw invalidSample
        }
        return Tuple(client: client, listener: listener)
    }

    private static func decode(_ endpoint: bigip_tcp_endpoint) throws(BigipError) -> Endpoint? {
        guard let address = text(endpoint.address) else { return nil }
        guard let ip = IPAddress(address) else { throw invalidSample }
        return Endpoint(.ip(ip), port: endpoint.port, routeDomain: endpoint.has_route_domain ? endpoint.route_domain : nil)
    }

    fileprivate static var invalidSample: BigipError {
        .internal(ErrorDetail(code: "bigip.swift.no-document", errorClass: "internal",
                              message: "the native TCP sample gave incomplete or invalid evidence"))
    }
}

extension TCPEvidence.Scope {
    fileprivate func encode(in arena: Arena) throws(BigipError) -> bigip_tcp_scope {
        switch self {
        case .exact:
            bigip_tcp_scope(kind: BIGIP_TCP_SCOPE_EXACT.rawValue, owner: nil, virtual_server: nil, virtual_address: nil)
        case .owner(let expected):
            bigip_tcp_scope(kind: BIGIP_TCP_SCOPE_OWNER.rawValue, owner: try expected.encode(in: arena),
                            virtual_server: nil, virtual_address: nil)
        case .localListener(let server, let address):
            bigip_tcp_scope(kind: BIGIP_TCP_SCOPE_LOCAL_LISTENER.rawValue, owner: nil,
                            virtual_server: try TCPEvidence.cString(server, in: arena),
                            virtual_address: try TCPEvidence.cString(address, in: arena))
        case .floatingListener(let server, let address, let owner):
            bigip_tcp_scope(kind: BIGIP_TCP_SCOPE_FLOATING_LISTENER.rawValue, owner: try owner.encode(in: arena),
                            virtual_server: try TCPEvidence.cString(server, in: arena),
                            virtual_address: try TCPEvidence.cString(address, in: arena))
        }
    }
}

extension TCPEvidence.Owner {
    fileprivate func encode(in arena: Arena) throws(BigipError) -> UnsafePointer<bigip_tcp_owner_scope>? {
        guard members.allSatisfy({ !$0.utf8.contains(0) }) else {
            throw .argument("TCP evidence member names cannot contain NUL")
        }
        return arena.buffer([bigip_tcp_owner_scope(
            group: try TCPEvidence.cString(group, in: arena), local: try TCPEvidence.cString(local, in: arena),
            members: arena.strings(members), member_count: members.count)])
    }
}

extension TmshDriver {
    /// Read one exact client-side TCP tuple and verify the appliance, ownership or listener scope.
    ///
    /// Ownership and listener scopes are checked again after the sample. Refusals throw a
    /// `BigipError` and return no sample. The call runs off the cooperative executor and
    /// accepts Swift task cancellation. The optional timeout rounds down to whole milliseconds.
    public func tcpConnection(
        _ query: TCPEvidence.Tuple, expected: TCPEvidence.Identity, scope: TCPEvidence.Scope = .exact,
        providers: Providers = .inMemory, timeout: Duration? = nil
    ) async throws -> TCPEvidence.Sample {
        let milliseconds = try TCPEvidence.timeoutMilliseconds(timeout)
        do {
            return try await offThePool(timeoutMilliseconds: milliseconds) { call in
                try self.readTCP(query, expected: expected, scope: scope, providers: providers, call: call)
            }
        } catch BigipError.cancelled(let detail) where detail.code == "bigip.call.cancelled" {
            throw CancellationError()
        }
    }

    private func readTCP(
        _ tuple: TCPEvidence.Tuple, expected: TCPEvidence.Identity, scope: TCPEvidence.Scope,
        providers: Providers, call: OpaquePointer
    ) throws(BigipError) -> TCPEvidence.Sample {
        let arena = Arena()
        // This read needs login credentials. It does not open a journal or resolve a write secret.
        let provider = try cProviders(Providers(password: providers.password))
        defer { withExtendedLifetime((arena, provider)) {} }
        var identity = try TCPEvidence.encode(expected, in: arena)
        var query = bigip_tcp_tuple(
            client: try TCPEvidence.encode(tuple.client, in: arena),
            listener: try TCPEvidence.encode(tuple.listener, in: arena))
        var requestScope = try scope.encode(in: arena)
        let sample = try make {
            bigip_connection_read_tcp(connection.handle.pointer, provider.pointer, &identity, &query, &requestScope,
                                      call, $0, $1)
        }
        defer { bigip_tcp_sample_free(sample) }
        return try TCPEvidence.decode(sample)
    }

    /// Verify TLS and attribute the exact socket to the named local-only or floating listener.
    ///
    /// The handshake and protected management reads share the probe timeout. A cancelled
    /// task receives no sample. The probe sends no TLS application data.
    public func observeTLSListener(
        _ probe: TCPEvidence.TLSProbe, expected: TCPEvidence.Identity, scope: TCPEvidence.Scope,
        providers: Providers = .inMemory
    ) async throws -> TCPEvidence.TLSListenerObservation {
        try Task.checkCancellation()
        switch scope {
        case .exact, .owner:
            throw BigipError.argument("TLS attribution requires a local or floating listener scope")
        case .localListener, .floatingListener:
            break
        }
        let milliseconds = try TLSHandshake.validatedTimeout(
            probe.endpoint, verificationName: probe.verificationName, timeout: probe.timeout)
        if let pin = probe.leafSHA256, pin.count != 32 {
            throw BigipError.argument("the TLS leaf fingerprint must have 32 bytes")
        }

        let observation = try await offThePool { call in
            try self.readTLSListener(probe, expected: expected, scope: scope, providers: providers,
                                     milliseconds: milliseconds, call: call)
        }
        try Task.checkCancellation()
        return observation
    }

    private func readTLSListener(
        _ probe: TCPEvidence.TLSProbe, expected: TCPEvidence.Identity, scope: TCPEvidence.Scope,
        providers: Providers, milliseconds: UInt64, call: OpaquePointer
    ) throws(BigipError) -> TCPEvidence.TLSListenerObservation {
        let arena = Arena()
        let provider = try cProviders(Providers(password: providers.password))
        defer { withExtendedLifetime((arena, provider)) {} }
        var identity = try TCPEvidence.encode(expected, in: arena)
        var binding = try scope.encode(in: arena)
        var input = bigip_tls_listener_probe(
            endpoint: arena.cString(probe.endpoint), verification_name: arena.cString(probe.verificationName),
            sni: probe.sni.native, route_domain: probe.routeDomain, ca_pem: arena.bytes(Array(probe.caPEM)),
            leaf_sha256: arena.bytes(probe.leafSHA256.map(Array.init) ?? []), timeout_ms: milliseconds)
        let observation = try make {
            bigip_connection_observe_tls_listener(connection.handle.pointer, provider.pointer, &identity, &binding,
                                                 &input, call, $0, $1)
        }
        defer { bigip_tls_listener_sample_free(observation) }
        var summary = bigip_tls_listener_summary()
        guard bigip_tls_listener_sample_get_summary(observation, &summary), let sample = summary.tcp else {
            throw TCPEvidence.invalidSample
        }
        return try TCPEvidence.TLSListenerObservation(
            handshake: TLSHandshake.copy(summary.tls.handshake, sni: probe.sni),
            local: TLSHandshake.SocketAddress(summary.tls.local), peer: TLSHandshake.SocketAddress(summary.tls.peer),
            sample: TCPEvidence.decode(sample))
    }
}

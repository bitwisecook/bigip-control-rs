// SPDX-License-Identifier: MIT

import BigipDriver
import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// The endpoint's role on the connection's client or origin leg.
public enum ConnectionEnd: Sendable, Hashable {
    case client, listener, translatedSource, origin

    fileprivate var native: bigip_connection_end {
        switch self {
        case .client: UInt32(BIGIP_CONNECTION_CLIENT)
        case .listener: UInt32(BIGIP_CONNECTION_LISTENER)
        case .translatedSource: UInt32(BIGIP_CONNECTION_TRANSLATED_SOURCE)
        case .origin: UInt32(BIGIP_CONNECTION_ORIGIN)
        }
    }

    fileprivate init?(_ native: bigip_connection_end) {
        switch native {
        case Self.client.native: self = .client
        case Self.listener.native: self = .listener
        case Self.translatedSource.native: self = .translatedSource
        case Self.origin.native: self = .origin
        default: return nil
        }
    }
}

/// Matches one endpoint by IP address, port, or both. An explicit route
/// domain must appear in the evidence.
public enum EndpointMatch: Sendable, Hashable {
    case address(IPAddress, routeDomain: UInt32? = nil)
    case port(UInt16)
    case socket(IPAddress, routeDomain: UInt32? = nil, port: UInt16)

    fileprivate var native: bigip_connection_endpoint {
        switch self {
        case .address(let ip, let domain): Self.native(ip: ip, routeDomain: domain, port: nil)
        case .port(let port): Self.native(ip: nil, routeDomain: nil, port: port)
        case .socket(let ip, let domain, let port): Self.native(ip: ip, routeDomain: domain, port: port)
        }
    }

    private static func native(ip: IPAddress?, routeDomain: UInt32?, port: UInt16?)
        -> bigip_connection_endpoint
    {
        var result = bigip_connection_endpoint()
        if let ip {
            result.family = ip.isIPv6 ? 6 : 4
            withUnsafeMutableBytes(of: &result.ip_bytes) { $0.copyBytes(from: ip.bytes) }
        }
        result.route_domain = routeDomain ?? 0
        result.has_route_domain = routeDomain != nil
        result.port = port ?? 0
        result.has_port = port != nil
        return result
    }

    fileprivate init?(_ native: bigip_connection_endpoint) {
        if let endpoint = ConnectionEndpoint(native) {
            if let port = endpoint.port {
                self = .socket(endpoint.ip, routeDomain: endpoint.routeDomain, port: port)
            } else {
                self = .address(endpoint.ip, routeDomain: endpoint.routeDomain)
            }
        } else if native.family == 0 && !native.has_route_domain && native.has_port {
            self = .port(native.port)
        } else {
            return nil
        }
    }
}

/// A conjunction of endpoint selectors and a positive row budget.
public struct ConnectionLookup: Sendable, Hashable {
    public let endpoints: [ConnectionEnd: EndpointMatch]
    public let maxRows: Int

    public init(endpoints: [ConnectionEnd: EndpointMatch], maxRows: Int) {
        self.endpoints = endpoints
        self.maxRows = maxRows
    }
}

/// An observed address, with its route domain and port when reported.
public struct ConnectionEndpoint: Sendable, Hashable {
    public let ip: IPAddress
    public let routeDomain: UInt32?
    public let port: UInt16?

    fileprivate init?(_ native: bigip_connection_endpoint) {
        let length: Int
        switch native.family {
        case 4: length = 4
        case 6: length = 16
        default: return nil
        }
        let bytes = withUnsafeBytes(of: native.ip_bytes) { Array($0.prefix(length)) }
        guard let ip = IPAddress(bytes: bytes) else { return nil }
        self.ip = ip
        routeDomain = native.has_route_domain ? native.route_domain : nil
        port = native.has_port ? native.port : nil
    }
}

/// Exact traffic counters on one leg. Nil means the device omitted the counter.
public struct ConnectionLegCounters: Sendable, Hashable {
    public let bytesReceived: UInt64?
    public let bytesSent: UInt64?
    public let packetsReceived: UInt64?
    public let packetsSent: UInt64?

    fileprivate init(_ native: bigip_leg_counters) {
        bytesReceived = counter(native.bytes_received)
        bytesSent = counter(native.bytes_sent)
        packetsReceived = counter(native.packets_received)
        packetsSent = counter(native.packets_sent)
    }
}

/// One flow. The translated source and origin are nil when the server leg
/// does not have those endpoints.
public struct ConnectionRow: Sendable, Hashable {
    public let client: ConnectionEndpoint
    public let listener: ConnectionEndpoint
    public let translatedSource: ConnectionEndpoint?
    public let origin: ConnectionEndpoint?
    public let clientLeg: ConnectionLegCounters
    public let originLeg: ConnectionLegCounters
    public let ipProtocol: UInt8?
    public let idleSeconds: UInt64?
    public let tmm: UInt64?
    public let slot: String?

    fileprivate init?(_ native: bigip_connection_row) {
        guard let client = ConnectionEndpoint(native.client), let listener = ConnectionEndpoint(native.listener)
        else { return nil }
        self.client = client
        self.listener = listener
        translatedSource = ConnectionEndpoint(native.appliance)
        origin = ConnectionEndpoint(native.origin)
        clientLeg = ConnectionLegCounters(native.client_leg)
        originLeg = ConnectionLegCounters(native.origin_leg)
        ipProtocol = counter(native.ip_protocol).flatMap(UInt8.init(exactly:))
        idleSeconds = counter(native.idle_seconds)
        tmm = counter(native.tmm)
        slot = native.has_slot ? copyText(native.slot) : nil
    }
}

/// A scoped observation of the connection table on one physical member.
public struct ConnectionLookupSample: Sendable, Hashable {
    /// The physical member and software that produced the observation.
    public struct Member: Sendable, Hashable, Decodable {
        public let member: String
        public let version: String
        public let build: String
    }

    public let device: Member
    public let query: ConnectionLookup
    /// The host reading time, if available.
    public let readStartedAt: Date?
    public let connections: [ConnectionRow]
    public let warning: String?

    fileprivate init(taking sample: OpaquePointer) throws(BigipError) {
        defer { bigip_connection_lookup_sample_free(sample) }
        var info = bigip_connection_lookup_info()
        guard bigip_connection_lookup_sample_info(sample, &info) else { throw lookupFault() }
        device = Member(
            member: copyText(info.device.member), version: copyText(info.device.version), build: copyText(info.device.build))
        var endpoints: [ConnectionEnd: EndpointMatch] = [:]
        for index in 0..<info.filter_count {
            var filter = bigip_connection_filter()
            guard bigip_connection_lookup_sample_filter(sample, index, &filter),
                let end = ConnectionEnd(filter.end), let match = EndpointMatch(filter.endpoint),
                endpoints.updateValue(match, forKey: end) == nil
            else { throw lookupFault() }
        }
        query = ConnectionLookup(endpoints: endpoints, maxRows: info.max_rows)
        readStartedAt = info.has_read_started_at
            ? Date(timeIntervalSince1970: Double(info.read_started_seconds) + Double(info.read_started_nanoseconds) / 1e9)
            : nil
        var rows: [ConnectionRow] = []
        rows.reserveCapacity(info.count)
        for index in 0..<info.count {
            var native = bigip_connection_row()
            guard bigip_connection_lookup_sample_row(sample, index, &native), let row = ConnectionRow(native)
            else { throw lookupFault() }
            rows.append(row)
        }
        connections = rows
        warning = info.has_warning ? copyText(info.warning) : nil
    }
}

extension RestDriver {
    /// Reads one live REST connection table using selectors across both legs.
    ///
    /// An out-of-scope or over-budget reply throws a typed SDK error. Task
    /// cancellation ends the read with `CancellationError`. The result owns
    /// its rows, metadata, scope and warnings.
    public func lookupConnections(_ query: ConnectionLookup, providers: Providers = .inMemory)
        async throws -> ConnectionLookupSample
    {
        guard !query.endpoints.isEmpty && query.maxRows > 0 else {
            throw BigipError.invalidArgument("a connection lookup needs a selector and a positive row budget")
        }
        let driver = handle
        return try await offThePool { call in
            let credentials = try cProviders(Providers(password: providers.password))
            let filters = query.endpoints.map { bigip_connection_filter(end: $0.key.native, endpoint: $0.value.native) }
            return try withExtendedLifetime((driver, credentials)) {
                try filters.withUnsafeBufferPointer { filters in
                    var request = bigip_connection_lookup(
                        filters: filters.baseAddress, filter_count: filters.count, max_rows: query.maxRows)
                    let sample = try make {
                        bigip_driver_lookup_connections(driver.pointer, credentials.pointer, &request, call, $0, $1)
                    }
                    return try ConnectionLookupSample(taking: sample)
                }
            }
        }
    }
}

private func lookupFault() -> BigipError {
    .internal(ErrorDetail(
        code: "bigip.swift.no-handle", errorClass: "internal", message: "the library returned an incomplete connection lookup sample"))
}

private func counter(_ native: bigip_optional_counter) -> UInt64? {
    native.present ? native.value : nil
}

private func copyText(_ native: bigip_bytes) -> String {
    String(decoding: UnsafeBufferPointer(start: native.data, count: native.length), as: UTF8.self)
}

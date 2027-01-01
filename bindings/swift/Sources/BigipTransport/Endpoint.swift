// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import CBigip

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#elseif canImport(Musl)
import Musl
#endif

/// An IPv4 or IPv6 address, without DNS.
public struct IPAddress: Sendable, Hashable, LosslessStringConvertible {
    /// The 4 or 16 bytes, in network order.
    public let bytes: [UInt8]

    /// Nil if there are not 4 or 16 bytes.
    public init?(bytes: [UInt8]) {
        guard bytes.count == 4 || bytes.count == 16 else { return nil }
        self.bytes = bytes
    }

    /// Nil if the text is not an address.
    public init?(_ description: String) {
        guard !description.utf8.contains(0) else { return nil }
        var bytes = [UInt8](repeating: 0, count: 16)
        if inet_pton(AF_INET, description, &bytes) == 1 {
            self.bytes = Array(bytes.prefix(4))
        } else if inet_pton(AF_INET6, description, &bytes) == 1 {
            self.bytes = bytes
        } else {
            return nil
        }
    }

    public var isIPv6: Bool { bytes.count == 16 }

    /// The shortest text, as RFC 5952 writes it.
    public var description: String {
        guard isIPv6 else { return bytes.map(String.init).joined(separator: ".") }
        let groups = stride(from: 0, to: 16, by: 2).map { UInt16(bytes[$0]) << 8 | UInt16(bytes[$0 + 1]) }
        // The longest run of two or more zeros, and the first of equal runs.
        var best = 0..<0
        var start = 0
        for (index, group) in groups.enumerated() {
            if group != 0 { start = index + 1 } else if index + 1 - start > max(best.count, 1) { best = start..<index + 1 }
        }
        let text = { (part: ArraySlice<UInt16>) in part.map { String($0, radix: 16) }.joined(separator: ":") }
        if best.isEmpty { return text(groups[...]) }
        return text(groups[..<best.lowerBound]) + "::" + text(groups[best.upperBound...])
    }
}

/// An address or a DNS name, with a port and a folder, such as `/Common/192.0.2.10%5:443`.
public struct Endpoint: Sendable, Hashable, LosslessStringConvertible {
    public enum Host: Sendable, Hashable, CustomStringConvertible {
        case ip(IPAddress)
        case name(String)

        public var description: String {
            switch self {
            case .ip(let ip): ip.description
            case .name(let name): name
            }
        }
    }

    public var host: Host
    /// The path of the folder with its partition, if the text has one.
    public var folder: String?
    public var routeDomain: UInt32?
    /// The port. Zero is every port.
    public var port: UInt16?

    public init(_ host: Host, port: UInt16? = nil, routeDomain: UInt32? = nil, folder: String? = nil) {
        self.host = host
        self.port = port
        self.routeDomain = routeDomain
        self.folder = folder
    }

    /// Reads the syntax of the BIG-IP. It does not use DNS. Nil for another text.
    public init?(_ description: String) {
        guard !description.utf8.contains(0), let endpoint = bigip_endpoint_parse(description, nil) else { return nil }
        self.init(taking: endpoint)
    }

    /// The endpoint of a member of a pool, from its full name and its address. Nil if the address is
    /// not known, such as for a DNS name.
    package init?(poolMember name: String, address: String?) {
        guard let endpoint = bigip_pool_member_endpoint(name, address) else { return nil }
        self.init(taking: endpoint)
    }

    private init(taking endpoint: UnsafePointer<bigip_endpoint>) {
        defer { bigip_endpoint_free(endpoint) }
        let found = endpoint.pointee
        let length = found.family == 4 ? 4 : found.family == 6 ? 16 : 0
        let bytes = withUnsafeBytes(of: found.ip_bytes) { Array($0.prefix(length)) }
        host = IPAddress(bytes: bytes).map(Host.ip) ?? .name(String(cString: found.address))
        folder = found.folder.map { String(cString: $0) }
        routeDomain = found.has_route_domain ? found.route_domain : nil
        port = found.port_spelling == nil ? nil : found.port
    }

    public var description: String {
        // An IPv6 address has a point before the port.
        var separator = ":"
        if case .ip(let ip) = host, ip.isIPv6 { separator = "." }
        return (folder.map { $0 + "/" } ?? "") + "\(host)" + (routeDomain.map { "%\($0)" } ?? "")
            + (port.map { "\(separator)\($0)" } ?? "")
    }
}

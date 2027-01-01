// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// Selects persistence records by client, node or exact pool member.
public enum PersistenceQuery: Sendable, Hashable {
    case client(IPAddress, routeDomain: UInt32? = nil)
    case node(IPAddress, routeDomain: UInt32? = nil)
    case poolMember(pool: String, address: IPAddress, routeDomain: UInt32? = nil, port: UInt16)

    fileprivate var wire: PersistenceScope {
        switch self {
        case .client(let ip, let domain):
            PersistenceScope(by: .client, address: .init(ip: ip.description, routeDomain: domain))
        case .node(let ip, let domain):
            PersistenceScope(by: .node, address: .init(ip: ip.description, routeDomain: domain))
        case .poolMember(let pool, let ip, let domain, let port):
            PersistenceScope(by: .poolMember, address: .init(ip: ip.description, routeDomain: domain),
                             pool: pool, port: port)
        }
    }
}

/// A complete count from a verified physical member and running build.
public struct PersistenceCount: Sendable, Hashable {
    public let device: ConnectionLookupSample.Member
    public let query: PersistenceQuery
    public let readStartedAt: Date
    public let records: UInt64
}

extension Device {
    /// Counts scoped records through the protected tmsh driver.
    ///
    /// The device and running build must match before and after the read.
    /// The result contains no persistence keys or raw records. Cancel the
    /// enclosing task to end the read.
    public func persistenceCount(_ query: PersistenceQuery) async throws -> PersistenceCount {
        let wire = query.wire
        if let port = wire.port, port == 0 {
            throw BigipError.invalidArgument("a persistence member query needs a nonzero port")
        }
        let payload = String(decoding: try JSONEncoder().encode(wire), as: UTF8.self)
        return try await offThePool { call in
            let reply: PersistenceReply
            do {
                reply = try document {
                    bigip_device_persistence_count(self.handle.pointer, payload, call, $0, $1)
                }
            } catch is DecodingError {
                throw persistenceFault()
            }
            guard reply.query.query == query, !reply.device.member.isEmpty,
                  reply.readStartedAt.nanos < 1_000_000_000
            else { throw persistenceFault() }
            let started = Double(reply.readStartedAt.seconds) + Double(reply.readStartedAt.nanos) / 1e9
            return PersistenceCount(device: reply.device, query: query,
                                    readStartedAt: Date(timeIntervalSince1970: started), records: reply.records)
        }
    }
}

private struct PersistenceScope: Codable {
    enum Scope: String, Codable {
        case client, node
        case poolMember = "pool_member"
    }

    struct Address: Codable {
        let ip: String
        let routeDomain: UInt32?

        enum CodingKeys: String, CodingKey {
            case ip
            case routeDomain = "route_domain"
        }
    }

    let by: Scope
    let address: Address
    var pool: String?
    var port: UInt16?

    var query: PersistenceQuery? {
        guard let ip = IPAddress(address.ip) else { return nil }
        switch by {
        case .client: return .client(ip, routeDomain: address.routeDomain)
        case .node: return .node(ip, routeDomain: address.routeDomain)
        case .poolMember:
            guard let pool, let port else { return nil }
            return .poolMember(pool: pool, address: ip, routeDomain: address.routeDomain, port: port)
        }
    }
}

private struct PersistenceReply: Decodable {
    struct Timestamp: Decodable {
        let seconds: UInt64
        let nanos: UInt32

        enum CodingKeys: String, CodingKey {
            case seconds = "secs_since_epoch"
            case nanos = "nanos_since_epoch"
        }
    }

    let device: ConnectionLookupSample.Member
    let query: PersistenceScope
    let readStartedAt: Timestamp
    let records: UInt64

    enum CodingKeys: String, CodingKey {
        case device, query, records
        case readStartedAt = "read_started_at"
    }
}

private func persistenceFault() -> BigipError {
    .internal(ErrorDetail(code: "bigip.swift.persistence-result", errorClass: "internal",
                          message: "the library returned an incomplete persistence count"))
}

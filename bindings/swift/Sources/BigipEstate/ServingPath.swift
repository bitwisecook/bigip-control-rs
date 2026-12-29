// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

/// One DNS wide IP and the two cohorts it can direct traffic to.
/// The order of the declaration does not determine which cohort is live.
public struct ServingPath: Equatable, Sendable {
    /// A named virtual server on a specific management authority.
    public struct Listener: Decodable, Equatable, Sendable {
        public let authority: String
        public let virtualServer: String

        public init(authority: String, virtualServer: String) {
            self.authority = authority
            self.virtualServer = virtualServer
        }
    }

    /// A DNS pool and its associated LTM listeners.
    public struct Cohort: Decodable, Equatable, Sendable {
        public let pool: String
        public let listeners: [Listener]

        public init(pool: String, listeners: [Listener]) {
            self.pool = pool
            self.listeners = listeners
        }

        fileprivate func native(_ arena: Arena) throws(BigipError) -> bigip_estate_cohort {
            var converted: [bigip_estate_listener] = []
            for listener in listeners {
                try Self.check(listener.authority, listener.virtualServer)
                converted.append(bigip_estate_listener(
                    authority: arena.cString(listener.authority), virtual_server: arena.cString(listener.virtualServer)))
            }
            try Self.check(pool)
            return bigip_estate_cohort(pool: arena.cString(pool), listeners: arena.buffer(converted),
                                       listener_count: converted.count)
        }

        fileprivate static func check(_ names: String...) throws(BigipError) {
            guard names.allSatisfy({ !$0.utf8.contains(0) }) else {
                throw BigipError.invalidArgument("serving path identifiers must not contain NUL")
            }
        }
    }

    public let name: String
    public let dnsAuthority: String
    public let wideIP: String
    public let first: Cohort
    public let second: Cohort

    public init(name: String, dnsAuthority: String, wideIP: String, first: Cohort, second: Cohort) {
        self.name = name
        self.dnsAuthority = dnsAuthority
        self.wideIP = wideIP
        self.first = first
        self.second = second
    }

    func native(_ arena: Arena) throws(BigipError) -> bigip_estate_serving_path {
        try Cohort.check(name, dnsAuthority, wideIP)
        return try bigip_estate_serving_path(
            name: arena.cString(name), dns: arena.cString(dnsAuthority), wide_ip: arena.cString(wideIP),
            cohorts: (first.native(arena), second.native(arena)))
    }
}

/// The two cohorts as observed during a stage read. This is a point-in-time
/// result. It does not reserve the traffic path or admit a run.
public struct ServingCohorts: Decodable, Equatable, Sendable {
    public let path: String
    public let dns: String
    public let live: ServingPath.Cohort
    public let idle: ServingPath.Cohort
}

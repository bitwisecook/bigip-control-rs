// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// What a cache of a device holds now.
public struct CacheStatus: Sendable, Hashable {
    /// The answers that it keeps.
    public let entries: Int
    /// Their approximate size.
    public let bytes: Int
    /// The answers that it gave.
    public let hits: UInt64
    /// The questions that it asked the device.
    public let misses: UInt64
    /// The writes that run or are in doubt. If there is one, each read goes to the device.
    public let writes: Int
}

extension Device {
    /// Reads the key of each object of a kind, such as `ltm/pool`, without its settings. A cache can answer.
    /// `BigipModel` adds a form that takes a struct.
    public func names(kind: String) async throws -> [Key] {
        let device = handle
        return try await offThePool { call in
            let keys = try make { bigip_device_names(device.pointer, kind, call, $0, $1) }
            defer { bigip_keys_free(keys) }
            return (0..<bigip_keys_count(keys)).compactMap { index in
                bigip_keys_at(keys, index).map { Key(borrowing: $0) }
            }
        }
    }

    /// The status of each cache in the driver, an inner cache before the outer one. No I/O.
    public func caches() throws(BigipError) -> [CacheStatus] {
        let caches = try make { bigip_device_caches(handle.pointer, $0, $1) }
        defer { bigip_caches_free(caches) }
        return (0..<bigip_caches_count(caches)).compactMap { index in
            bigip_caches_at(caches, index).map { status in
                let status = status.pointee
                return CacheStatus(
                    entries: status.entries, bytes: status.bytes, hits: status.hits, misses: status.misses,
                    writes: status.writes)
            }
        }
    }

    /// Empties each cache of the device, for example after a change in the Configuration utility.
    public func clearCaches() throws(BigipError) {
        try attempt { bigip_device_clear_caches(handle.pointer, $0) }
    }
}

extension View {
    /// The time of the oldest answer in the view, or nil for an archive. Without a cache, it is the time of
    /// the load. It takes no part in the equality of a view.
    public var readAt: Date? {
        var time: Int64 = 0
        guard bigip_view_read_at(native.handle.pointer, &time) else { return nil }
        return Date(timeIntervalSince1970: Double(time) / 1000)
    }
}

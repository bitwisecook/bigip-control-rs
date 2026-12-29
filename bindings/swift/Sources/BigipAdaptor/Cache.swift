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
    /// The writes that run or are in doubt. While there is one, the device answers.
    public let writes: Int
}

/// The options of a load for the library, with the memory that they point at.
package struct NativeLoad {
    private let arena = Arena()
    private let keys: [Handle]
    private var options = bigip_load_options()

    package init(kinds: [String], keys: [Key], follow: [String], whole: Bool, partial: Bool) throws(BigipError) {
        self.keys = try keys.map { key throws(BigipError) in Handle(try key.make(), free: bigip_key_free) }
        options.kinds = arena.strings(kinds)
        options.kind_count = kinds.count
        options.keys = arena.buffer(self.keys.map { Optional($0.pointer) })
        options.key_count = keys.count
        options.follow = arena.strings(follow)
        options.follow_count = follow.count
        options.whole = whole
        options.partial = partial
    }

    /// Lends the options to one call of the library.
    package func make(
        call: OpaquePointer?,
        _ load: (
            UnsafePointer<bigip_load_options>, UnsafeMutablePointer<OpaquePointer?>,
            UnsafeMutablePointer<OpaquePointer?>
        ) -> bigip_result
    ) throws(BigipError) -> OpaquePointer {
        var options = self.options
        options.call = call
        return try withExtendedLifetime(self) { () throws(BigipError) in
            try BigipErrors.make { load(&options, $0, $1) }
        }
    }
}

extension Device {
    /// Reads the key of each object of a kind, such as `ltm/pool`, without its settings. The device answers.
    /// `BigipModel` adds a form that takes a struct.
    public func names(kind: String) async throws -> [Key] {
        try await namesKept(kind: kind, maxAgeMilliseconds: 0)
    }

    /// As ``names(kind:)``, and permits a kept answer by the rule of
    /// ``loadKept(kinds:keys:follow:whole:partial:maxAgeMilliseconds:)``.
    public func namesKept(kind: String, maxAgeMilliseconds: UInt64) async throws -> [Key] {
        let device = handle
        return try await offThePool { call in
            let keys = try make { bigip_device_names_kept(device.pointer, kind, maxAgeMilliseconds, call, $0, $1) }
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

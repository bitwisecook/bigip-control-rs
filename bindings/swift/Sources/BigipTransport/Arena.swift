// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import CBigip

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// C memory for the arguments of one call. It frees all of it at the end of its life.
package final class Arena {
    private var blocks: [UnsafeMutableRawPointer] = []

    package init() {}

    deinit {
        for block in blocks { free(block) }
    }

    package func cString(_ string: String) -> UnsafePointer<CChar> {
        let copy = strdup(string)!
        blocks.append(UnsafeMutableRawPointer(copy))
        return UnsafePointer(copy)
    }

    package func optionalCString(_ string: String?) -> UnsafePointer<CChar>? {
        string.map { cString($0) }
    }

    package func buffer<T>(_ items: [T]) -> UnsafePointer<T>? {
        if items.isEmpty { return nil }
        let pointer = UnsafeMutablePointer<T>.allocate(capacity: items.count)
        pointer.initialize(from: items, count: items.count)
        blocks.append(UnsafeMutableRawPointer(pointer))
        return UnsafePointer(pointer)
    }

    package func bytes(_ items: [UInt8]) -> bigip_bytes {
        bigip_bytes(data: buffer(items), length: items.count)
    }

    package func strings(_ items: [String]) -> UnsafePointer<UnsafePointer<CChar>?>? {
        buffer(items.map { Optional(cString($0)) })
    }
}

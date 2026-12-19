// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/// A handle of the library. The library makes each handle safe to share between threads.
package final class Handle: @unchecked Sendable {
    package let pointer: OpaquePointer
    private let free: (OpaquePointer) -> Void

    package init(_ pointer: OpaquePointer, free: @escaping (OpaquePointer) -> Void) {
        self.pointer = pointer
        self.free = free
    }

    deinit {
        free(pointer)
    }
}

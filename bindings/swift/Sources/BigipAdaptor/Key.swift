// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// The key of an object: its catalogue kind and its full name. `Device.key(kind:path:)`
/// makes one, and a view gives the key of each observation.
public struct Key: Sendable, Hashable, CustomStringConvertible {
    public let kind: String
    public let name: String

    init(borrowing key: OpaquePointer) {
        kind = text(bigip_key_kind(key)) ?? ""
        name = text(bigip_key_name(key)) ?? ""
    }

    public var description: String { "\(kind) \(name)" }
}

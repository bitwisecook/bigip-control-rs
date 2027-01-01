// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// The key of an object: its catalogue kind and its full name. A view gives the key of each
/// observation. The key of a part also has the
/// key of its object, so the same name in two objects gives two different keys.
public struct Key: Sendable, Hashable, CustomStringConvertible {
    public let kind: String
    public let name: String
    /// The key of the object, in an array because a structure cannot contain itself.
    private let owner: [Key]

    private init(kind: String, name: String, owner: Key) {
        self.kind = kind
        self.name = name
        self.owner = [owner]
    }

    /// The key of an object of a catalogue kind, such as `ltm/pool`. The one object of a kind
    /// without names has an empty name. The first use of the key checks the kind.
    public init(kind: String, name: String = "") {
        self.kind = kind
        self.name = name
        owner = []
    }

    package init(borrowing key: OpaquePointer) {
        kind = text(bigip_key_kind(key)) ?? ""
        name = text(bigip_key_name(key)) ?? ""
        owner = bigip_key_parent(key).map { [Key(borrowing: $0)] } ?? []
    }

    /// The key of the object that has a part, or nil for a key of no part.
    public var parent: Key? { owner.first }

    /// The key of a part, such as a member of a pool: `ltm/pool/members` and `/Common/web1:80`.
    /// `Edit.add` and `Edit.delete` take it. No I/O.
    public func part(kind: String, name: String) -> Key { Key(kind: kind, name: name, owner: self) }

    /// Makes the C key. The caller frees it. No I/O.
    package func make() throws(BigipError) -> OpaquePointer {
        guard let parent else { return try BigipErrors.make { bigip_key_new(kind, name, $0, $1) } }
        let owner = try parent.make()
        defer { bigip_key_free(owner) }
        return try BigipErrors.make { bigip_key_part(owner, kind, name, $0, $1) }
    }

    public var description: String { "\(kind) \(name)" }
}

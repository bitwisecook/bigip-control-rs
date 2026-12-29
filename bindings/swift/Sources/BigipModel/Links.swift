// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipErrors

/// A link to an object, with its state. The object can be missing from the view.
public struct Link<Object: Sendable>: Sendable, CustomStringConvertible {
    let view: BigipAdaptor.View
    let entry: LinkEntry

    /// The full name of the target.
    public var name: String { entry.name }

    /// True if the view has the target.
    public var isLoaded: Bool { entry.key != nil }

    /// Why the view does not have the target, or nil.
    public var error: BigipError? { entry.error }

    /// The object at the end of the link. It throws `error` if the view does not have it.
    public var target: Object {
        get throws(BigipError) {
            guard let key = entry.key else { throw entry.error ?? .notRecognised("\(name): no reason") }
            guard let object = try view.object(key) as? Object else {
                throw .notRecognised("\(key) has another kind than the field permits")
            }
            return object
        }
    }

    public var description: String { entry.reason.map { "\(name) (\($0))" } ?? name }
}

/// A link, or a word that the device takes in its place, such as `automap`.
public enum LinkOrWord<Object: Sendable>: Sendable, CustomStringConvertible {
    case link(Link<Object>)
    case word(String)

    public var description: String {
        switch self {
        case .link(let link): link.description
        case .word(let word): word
        }
    }
}

/// The links of a field, in the order of the device. `objects()` follows them.
public struct Links<Object: Sendable>: RandomAccessCollection, Sendable, CustomStringConvertible {
    private let view: BigipAdaptor.View
    private let from: BigipAdaptor.Key
    private let field: String
    private let through: String?
    private let links: [Link<Object>]

    init(view: BigipAdaptor.View, from: BigipAdaptor.Key, field: String, through: String?, kind: String? = nil)
        throws(BigipError)
    {
        self.view = view
        self.from = from
        self.field = field
        self.through = through
        links = try view.links(of: from, field: field, through: through, kind: kind)
            .map { Link(view: view, entry: $0) }
    }

    public var startIndex: Int { links.startIndex }
    public var endIndex: Int { links.endIndex }
    public subscript(position: Int) -> Link<Object> { links[position] }

    /// The object at the end of each link. It throws at the first link to an object that the view
    /// does not have.
    public func objects() throws(BigipError) -> [Object] {
        try links.map { link throws(BigipError) in try link.target }
    }

    /// The object at the end of each link to one kind, such as `objects(Ltm.ProfileClientSsl.self)`.
    /// It throws at the first link that can lead to the kind and has no object.
    public func objects<Kind: TypedObject>(_ type: Kind.Type) throws(BigipError) -> [Kind] {
        try Links<Kind>(view: view, from: from, field: field, through: through, kind: Kind.kind).objects()
    }

    /// The name of each target.
    public var names: [String] { links.map(\.name) }

    public var description: String { links.description }
}

/// The parts of an object, such as the members of a pool, in the order of the device.
public struct Parts<Part: TypedObject>: RandomAccessCollection, Sendable, Hashable {
    let parts: [Part]

    public var startIndex: Int { parts.startIndex }
    public var endIndex: Int { parts.endIndex }
    public subscript(position: Int) -> Part { parts[position] }

    /// The part of a full name, such as `/Common/web1:80`, or nil if the object does not have it.
    public subscript(name: String) -> Part? { parts.first { $0.name == name } }

    /// The name of each part.
    public var names: [String] { parts.map(\.name) }
}

/// The objects of a view with a link to one object.
public struct Users: RandomAccessCollection, Sendable {
    /// An object with a link, and the field that has the link.
    public struct User: Sendable {
        /// The object, or the part of an object.
        public let object: any BigipObject
        /// The catalogue name of the field.
        public let field: String

        /// The object, or the object that owns it if it is a part.
        public var owner: any BigipObject {
            var owner = object
            while let parent = owner.parent { owner = parent }
            return owner
        }
    }

    let users: [User]
    /// False if the load did not read every kind that can have such a link: an empty list is then
    /// no proof.
    public let isComplete: Bool

    public var startIndex: Int { users.startIndex }
    public var endIndex: Int { users.endIndex }
    public subscript(position: Int) -> User { users[position] }
}

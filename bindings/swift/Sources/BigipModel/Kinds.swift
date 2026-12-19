// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The base of the generated structs of the model.
//
// `bigip-control-generate swift` writes one file for each module of the catalogue, such as
// `Ltm.swift` with the namespace `Ltm`. Each kind has a struct that reads an observation, and
// each kind that the library can manage also has an edit struct that changes one object through
// a transaction:
//
//     import BigipAdaptor
//     import BigipModel
//
//     let key = try device.key(kind: Ltm.Pool.kind, path: "/Common/web")
//     let view = try await device.load(keys: [key])
//     let pool = try Ltm.Pool(view[key]!)
//     try pool.loadBalancingMode                  // String?, nil when it is not set
//     try pool.members["/Common/web1:80"]?.ratio
//
//     let edit = try Ltm.PoolEdit(tx, key)
//     try edit.set(descriptionValue: "checkout")
//     try edit.members["/Common/web1:80"].set(ratio: 5)
//     try edit.clearDescription()
//
// A field gives nil when it is not set or is null. A field that the load did not read throws
// `BigipErrors.BigipError.notLoaded`, so an absent value never looks empty. Reads and edits do no I/O, so
// they are synchronous: only the load and the commit of the transaction wait.

import BigipAdaptor
import BigipErrors

/// What a program can do with the objects of a kind.
public enum KindAccess: String, Sendable, Hashable {
    /// A reviewed kind: read, then change through a transaction.
    case manage
    /// A kind with captured fields: read only.
    case read
    /// A kind with no fields: a link can name it.
    case refer
}

/// An object of one kind, read from an observation of a view.
public protocol ModelObject: Sendable, Hashable {
    /// The kind, such as `ltm/pool`.
    static var kind: String { get }
    /// What a program can do with the objects of the kind.
    static var access: KindAccess { get }
    /// The observation.
    var observation: BigipAdaptor.Observation { get }
    /// Reads an observation. It throws `BigipErrors.BigipError.invalid` for an observation of another kind.
    init(_ observation: BigipAdaptor.Observation) throws(BigipErrors.BigipError)
}

extension ModelObject {
    /// The key of the object.
    public var key: BigipAdaptor.Key { observation.key }

    /// The full path, such as `/Common/web`.
    public var name: String { observation.key.name }

    /// The state of a field by its catalogue name, such as `default-pool`.
    public func fieldState(_ field: String) -> BigipAdaptor.Field.State {
        observation.field(field)?.state ?? .unread
    }

    /// Each object of this kind in the view, by its full path.
    public static func allIn(_ view: BigipAdaptor.View) -> [String: Self] {
        var found: [String: Self] = [:]
        for observation in view.observations where observation.key.kind == kind {
            if let object = try? Self(observation) {
                found[observation.key.name] = object
            }
        }
        return found
    }
}

/// Where the changes of an edit struct go: a transaction, the key of an object, and the path of
/// a part of it, such as `["members", "/Common/web1:80"]`.
public struct EditTarget: Sendable {
    /// The transaction.
    public let transaction: BigipAdaptor.Transaction
    /// The key of the object.
    public let key: BigipAdaptor.Key
    /// The path of a part, or empty for the object.
    public let path: [String]

    /// The target of an object. It throws `BigipErrors.BigipError.invalid` for a key of another kind.
    public init(_ transaction: BigipAdaptor.Transaction, _ key: BigipAdaptor.Key, _ kind: String, _ type: String) throws(BigipErrors.BigipError) {
        guard key.kind == kind else {
            throw BigipErrors.BigipError.invalidArgument("\(type) edits \(kind), not \(key.kind)")
        }
        self.init(transaction: transaction, key: key, path: [])
    }

    init(transaction: BigipAdaptor.Transaction, key: BigipAdaptor.Key, path: [String]) {
        self.transaction = transaction
        self.key = key
        self.path = path
    }

    /// Sets a field.
    public func set(_ field: String, _ value: BigipAdaptor.Value) throws(BigipErrors.BigipError) {
        try transaction.set(key, path + [field], to: value)
    }

    /// Gives a field back its default.
    public func clear(_ field: String) throws(BigipErrors.BigipError) {
        try transaction.clear(key, path + [field])
    }

    /// The target of the part of a name.
    func part(_ field: String, _ name: String) -> EditTarget {
        EditTarget(transaction: transaction, key: key, path: path + [field, name])
    }
}

/// The changes to one object, or to one part of it, in a transaction.
public protocol ModelEdit: Sendable {
    /// The kind, such as `ltm/pool`.
    static var kind: String { get }
    /// Where the changes go.
    var _target: EditTarget { get }
    /// The edit of a target.
    init(_target: EditTarget)
}

extension ModelEdit {
    /// The key of the object.
    public var key: BigipAdaptor.Key { _target.key }
}

/// The edits of the parts of an object, by name.
public struct PartsEdit<Part: ModelEdit>: Sendable {
    let target: EditTarget
    let field: String

    public init(_ target: EditTarget, _ field: String) {
        self.target = target
        self.field = field
    }

    /// The edit of the part of a name.
    public subscript(name: String) -> Part {
        Part(_target: target.part(field, name))
    }
}

/// The readers of the generated structs. They are public only for the generated sources.
public enum _Read {
    public static func check(_ observation: BigipAdaptor.Observation, _ kind: String, _ type: String) throws(BigipErrors.BigipError) {
        guard observation.key.kind == kind else {
            throw BigipErrors.BigipError.invalidArgument("\(type) reads \(kind), not \(observation.key.kind)")
        }
    }

    /// The value of a known field, or nil when it is not set or is null.
    static func value(_ observation: BigipAdaptor.Observation, _ kind: String, _ field: String) throws(BigipErrors.BigipError) -> BigipAdaptor.Value? {
        switch observation.field(field)?.state ?? .unread {
        case .known(let value): return value
        case .null, .unset: return nil
        case .unread: throw BigipErrors.BigipError.notLoaded(field: field, of: kind, reason: "the load did not read it")
        case .opaque: throw BigipErrors.BigipError.notLoaded(field: field, of: kind, reason: "its value is opaque")
        }
    }

    /// The text of a value, as the other bindings give it.
    static func text(of value: BigipAdaptor.Value) -> String {
        switch value {
        case .text(let s), .address(let s), .endpoint(let s): return s
        case .integer(let i): return String(i)
        case .flag(let b): return b ? "true" : "false"
        case .list(let items): return items.map { text(of: $0) }.joined(separator: " ")
        }
    }

    public static func text(_ observation: BigipAdaptor.Observation, _ kind: String, _ field: String) throws(BigipErrors.BigipError) -> String? {
        try value(observation, kind, field).map { text(of: $0) }
    }

    public static func integer(_ observation: BigipAdaptor.Observation, _ kind: String, _ field: String) throws(BigipErrors.BigipError) -> Int64? {
        guard let value = try value(observation, kind, field) else { return nil }
        switch value {
        case .integer(let i): return i
        case .flag(let b): return b ? 1 : 0
        default:
            let text = text(of: value)
            guard let number = Int64(text) else {
                throw BigipErrors.BigipError.invalidArgument("\(kind) \(field) is not an integer: \(text)")
            }
            return number
        }
    }

    public static func flag(_ observation: BigipAdaptor.Observation, _ kind: String, _ field: String) throws(BigipErrors.BigipError) -> Bool? {
        guard let value = try value(observation, kind, field) else { return nil }
        if case .flag(let b) = value { return b }
        return ["true", "yes", "enabled", "enable"].contains(text(of: value).lowercased())
    }

    public static func links(_ observation: BigipAdaptor.Observation, _ kind: String, _ field: String) throws(BigipErrors.BigipError) -> [String]? {
        guard let value = try value(observation, kind, field) else { return nil }
        if case .list(let items) = value { return items.map { text(of: $0) } }
        let name = text(of: value)
        return name.isEmpty || name == "none" ? [] : [name]
    }

    public static func parts<Part>(
        _ observation: BigipAdaptor.Observation, _ kind: String, _ make: (BigipAdaptor.Observation) -> Part
    ) -> [String: Part] {
        var found: [String: Part] = [:]
        for part in observation.parts where part.observation.key.kind == kind {
            found[part.name] = make(part.observation)
        }
        return found
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipErrors
import BigipSecret
import Foundation

/// The changes to one object, or to one part of it. A property sets a field, and nil gives the field its
/// default. A property that the program did not set gives nil: read the values from the object.
public protocol ModelEdit {
    /// The kind, such as `ltm/pool`.
    static var kind: String { get }
    var _changes: Changes { get }
    init(_changes: Changes)
}

/// The changes that an edit collects.
public final class Changes {
    fileprivate enum Action {
        case set(BigipAdaptor.Value)
        case secret(SecretToken)
        case clear
        /// The removal of a part: the path is empty.
        case remove
        case invalid(BigipError)
    }

    fileprivate final class Log {
        var entries: [(key: BigipAdaptor.Key, path: [String], action: Action, value: Any?)] = []
    }

    fileprivate let log: Log
    /// The key of the object or the part, and the path of the part in its object.
    fileprivate let key: BigipAdaptor.Key
    fileprivate let path: [String]

    init(_ key: BigipAdaptor.Key) {
        self.key = key
        path = []
        log = Log()
    }

    private init(_ key: BigipAdaptor.Key, _ path: [String], _ log: Log) {
        self.key = key
        self.path = path
        self.log = log
    }

    fileprivate func add(_ field: String, _ action: Action, _ value: Any? = nil) {
        log.entries.append((key, path + [field], action, value))
    }

    fileprivate func last(_ field: String) -> Any? {
        log.entries.last { $0.key == key && $0.path == path + [field] }?.value
    }

    /// A member without a partition is in the partition of its pool.
    private func full(_ kind: String, _ name: String) -> String {
        guard kind == "ltm/pool/members", !name.hasPrefix("/") else { return name }
        let partition = key.name.split(separator: "/").first.map(String.init)
        return "/\(key.name.hasPrefix("/") ? partition ?? "Common" : "Common")/\(name)"
    }

    fileprivate func part(_ field: String, _ kind: String, _ name: String) -> Changes {
        let name = full(kind, name)
        return Changes(key.part(kind: kind, name: name), path + [field, name], log)
    }

    fileprivate func remove(_ kind: String, _ name: String) {
        log.entries.append((key.part(kind: kind, name: full(kind, name)), [], .remove, nil))
    }

    fileprivate func apply(to transaction: BigipAdaptor.Transaction) throws(BigipError) {
        for case (_, _, .invalid(let error), _) in log.entries { throw error }
        for (key, path, action, _) in log.entries {
            switch action {
            case .set(let value): try transaction.set(self.key, path, to: value)
            case .secret(let token): try transaction.secret(self.key, path, token)
            case .clear: try transaction.clear(self.key, path)
            case .remove: try transaction.delete(key)
            case .invalid: break
            }
        }
    }
}

extension BigipAdaptor.Transaction {
    /// Edits an object. The block sets properties of the edit, and the changes are then in the draft.
    /// If the block or one of its values fails, the draft does not change. No I/O.
    ///
    ///     try tx.edit(pool) { pool in
    ///         pool.description = "checkout"
    ///         pool.members["web1:80"].ratio = 5
    ///     }
    public func edit<Object: Editable>(_ target: some Named<Object>, _ body: (Object.Edit) throws -> Void) throws {
        let changes = Changes(target.ref)
        try body(Object.Edit(_changes: changes))
        try changes.apply(to: self)
    }

    /// Creates an object, and sets its fields in a block. No I/O.
    public func add<Object: Editable>(
        _ target: some Named<Object>, _ body: (Object.Edit) throws -> Void = { _ in }
    ) throws {
        let changes = Changes(target.ref)
        try body(Object.Edit(_changes: changes))
        try add(target.ref, [:])
        try changes.apply(to: self)
    }

    /// Deletes an object. No I/O.
    public func delete(_ target: some Target) throws(BigipError) { try delete(target.ref) }
}

/// The edits of the parts of an object, by name.
public struct PartsEdit<Part: ModelEdit> {
    let owner: Changes
    let field: String

    /// The edit of the part of a name. A member of a pool without a partition is in the partition of
    /// the pool.
    public subscript(name: String) -> Part { Part(_changes: owner.part(field, Part.kind, name)) }

    /// Removes a part, and leaves the others.
    public func remove(_ name: String) { owner.remove(Part.kind, name) }
}

/// An object, or a word that the device takes in its place, such as `automap`.
public enum NamedOrWord<Object: TypedObject>: Sendable {
    case object(any Named<Object>)
    case word(String)
}

// The setters of the generated structs.
extension ModelEdit {
    func _get<T>(_ field: String) -> T? { _changes.last(field) as? T }

    private func set<T>(_ field: String, _ value: T?, _ make: (T) -> BigipAdaptor.Value) {
        guard let value else { return _changes.add(field, .clear) }
        _changes.add(field, .set(make(value)), value)
    }

    func _set(_ field: String, _ value: String?) { set(field, value) { .text($0) } }
    func _set(_ field: String, _ value: Int?) { set(field, value) { .integer(Int64($0)) } }
    func _set(_ field: String, _ value: Bool?) { set(field, value) { .flag($0) } }
    func _set(_ field: String, _ value: Bool?, _ on: String, _ off: String) {
        set(field, value) { .text($0 ? on : off) }
    }
    func _set(_ field: String, _ value: NumberOrWord?) {
        set(field, value) {
            switch $0 {
            case .number(let number): .integer(Int64(number))
            case .word(let word): .text(word)
            }
        }
    }
    func _set(_ field: String, _ value: Date?) { set(field, value) { .integer(Int64($0.timeIntervalSince1970)) } }
    func _set(_ field: String, _ value: Address?) { set(field, value) { .address($0.description) } }
    func _set(_ field: String, _ value: Endpoint?) { set(field, value) { .endpoint($0.description) } }
    func _set(_ field: String, _ value: IPNetwork?) { set(field, value) { .text($0.description) } }

    func _set(_ field: String, _ value: ProbeTarget?) { set(field, value) { .text($0.description) } }
    func _set(_ field: String, _ value: MonitorRule?) { set(field, value) { .text($0.description) } }

    func _set(_ field: String, word value: (some Word)?) {
        if let value, !value.isKnown {
            return refuse(field, "\(value.text) is not a word of the field")
        }
        set(field, value) { .text($0.text) }
    }

    func _set(_ field: String, _ value: [String]?) { set(field, value) { .list($0.map { .text($0) }) } }
    func _set(_ field: String, _ value: [NumberOrWord]?) {
        set(field, value) {
            .list(
                $0.map {
                    switch $0 {
                    case .number(let number): .integer(Int64(number))
                    case .word(let word): .text(word)
                    }
                })
        }
    }
    func _set<T>(_ field: String, _ value: [ValueOrText<T>]?) {
        set(field, value) { .list($0.map { .text($0.description) }) }
    }
    func _set(_ field: String, words value: [some Word]?) {
        if let unknown = value?.first(where: { !$0.isKnown }) {
            return refuse(field, "\(unknown.text) is not a word of the field")
        }
        set(field, value) { .list($0.map { .text($0.text) }) }
    }

    func _set(_ field: String, _ value: SecretToken?) {
        guard let value else { return _changes.add(field, .clear) }
        _changes.add(field, .secret(value), value)
    }

    func _set<Object>(_ field: String, link value: (any Named<Object>)?) {
        set(field, value) { .text($0.ref.name) }
    }

    func _set<Object>(_ field: String, links value: [any Named<Object>]?) {
        set(field, value) { .list($0.map { .text($0.ref.name) }) }
    }

    func _set<Object>(_ field: String, _ value: NamedOrWord<Object>?) {
        set(field, value) {
            switch $0 {
            case .object(let object): .text(object.ref.name)
            case .word(let word): .text(word)
            }
        }
    }

    func _set(_ field: String, target value: (any Target)?, _ kinds: [String]) {
        if let value, !allowed(field, value, kinds) { return }
        set(field, value) { .text($0.ref.name) }
    }

    func _set(_ field: String, targets value: [any Target]?, _ kinds: [String]) {
        if let value, !value.allSatisfy({ allowed(field, $0, kinds) }) { return }
        set(field, value) { .list($0.map { .text($0.ref.name) }) }
    }

    private func allowed(_ field: String, _ target: any Target, _ kinds: [String]) -> Bool {
        if kinds.isEmpty || kinds.contains(target.ref.kind) { return true }
        refuse(field, "it takes \(kinds.joined(separator: " or ")), not \(target.ref.kind)")
        return false
    }

    private func refuse(_ field: String, _ message: String) {
        _changes.add(field, .invalid(.invalidArgument("\(_changes.key) \(field): \(message)")))
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The objects of a view. `bigip-control-generate swift` writes one file for each module of the
// catalogue, such as `Ltm.swift` with the namespace `Ltm`. Each kind has a struct, and each kind
// that the library can manage also has an edit struct. Only a load and a commit do I/O.
//
// A property gives nil when the field is not set on the device. When the view does not have the
// value, such as a field that the load did not read, the property throws, so an absent value never
// looks empty.

import BigipAdaptor
import BigipErrors
import CBigip
import Foundation

/// What a program can do with the objects of a kind.
public enum KindAccess: String, Sendable, Hashable {
    /// A reviewed kind: read, then change through a transaction.
    case manage
    /// A kind with captured fields: read only.
    case read
    /// A kind with no fields: a link can name it.
    case refer
}

/// An object, or the name of one. A load, an edit and a delete take it.
public protocol Target: Sendable {
    /// The key: the kind and the name.
    var ref: BigipAdaptor.Key { get }
}

/// An object of one kind, or the name of one. A field with a link to the kind takes it.
public protocol Named<Object>: Target {
    associatedtype Object: TypedObject
}

/// The name of an object of one kind, such as `Ltm.Pool.named("/Common/web")`. It needs no view, and
/// the object does not have to exist.
public struct Ref<Object: TypedObject>: Named, Hashable, CustomStringConvertible {
    public let ref: BigipAdaptor.Key

    public init(_ name: String) { ref = BigipAdaptor.Key(kind: Object.kind, name: name) }

    public var description: String { ref.description }
}

/// An object of a view, of any kind. Use `switch object { case let pool as Ltm.Pool: … }` for its fields.
public protocol BigipObject: Target, CustomDebugStringConvertible {
    /// The view that the object came from.
    var view: BigipAdaptor.View { get }
    /// The facts of the object, with the driver and the state of each field.
    var observation: BigipAdaptor.Observation { get }
}

extension BigipObject {
    public var ref: BigipAdaptor.Key { observation.key }

    /// The full name, such as `/Common/web`.
    public var name: String { observation.key.name }

    /// The kind, such as `ltm/pool`.
    public var kind: String { observation.key.kind }

    public var debugDescription: String { observation.key.description }

    /// The object that this part belongs to, or nil if it is not a part.
    public var parent: (any BigipObject)? {
        observation.key.parent.flatMap { key in view[key].map { Catalogue.read(view, $0) } }
    }

    /// The objects of the view with a link to this one.
    public var usedBy: Users {
        get throws(BigipError) {
            let found = try view.users(of: ref)
            return Users(
                users: found.entries.compactMap { entry in
                    entry.key.flatMap { view[$0] }.map {
                        Users.User(object: Catalogue.read(view, $0), field: entry.field)
                    }
                }, isComplete: found.complete)
        }
    }

    /// The state of a field by its catalogue name, such as `default-pool`. It does not throw.
    public func fieldState(_ field: String) -> BigipAdaptor.Field.State {
        observation.field(field)?.state ?? .unread
    }
}

/// An object of one kind of the catalogue. Two objects are equal if their keys and their facts are
/// equal.
public protocol TypedObject: BigipObject, Named, Hashable where Object == Self {
    /// The kind, such as `ltm/pool`.
    static var kind: String { get }
    /// What a program can do with the objects of the kind.
    static var access: KindAccess { get }
    /// Reads an observation of the kind. The calls of a view, such as `object(_:named:)`, do it.
    init(view: BigipAdaptor.View, observation: BigipAdaptor.Observation)
}

extension TypedObject {
    /// The name of an object of this kind. It needs no view, and the object does not have to exist.
    public static func named(_ name: String) -> Ref<Self> { Ref(name) }

    public static func == (one: Self, other: Self) -> Bool { one.observation == other.observation }

    public func hash(into hasher: inout Hasher) { hasher.combine(ref) }
}

/// A kind that the library can manage.
public protocol Editable: TypedObject {
    /// The struct that changes an object of the kind.
    associatedtype Edit: ModelEdit
}

/// An object of a kind that this version has no struct for.
public struct OtherObject: BigipObject, Hashable {
    public let view: BigipAdaptor.View
    public let observation: BigipAdaptor.Observation

    public static func == (one: Self, other: Self) -> Bool { one.observation == other.observation }

    public func hash(into hasher: inout Hasher) { hasher.combine(ref) }
}

extension Catalogue {
    private static let types: [String: any TypedObject.Type] =
        Dictionary(kinds.map { ($0.kind, $0) }, uniquingKeysWith: { first, _ in first })

    static func read(_ view: BigipAdaptor.View, _ observation: BigipAdaptor.Observation) -> any BigipObject {
        types[observation.key.kind]?.init(view: view, observation: observation)
            ?? OtherObject(view: view, observation: observation)
    }
}

extension BigipAdaptor.Device {
    /// Loads every object of some kinds, such as `load(Ltm.Virtual.self, follow: ["pool"])`.
    /// - Parameter type: The first generated object type to read.
    /// - Parameter more: Additional object types to read in the same load.
    /// - Parameter follow: Paths of links with the catalogue names of the fields. The view then also
    ///   has the objects at their ends.
    /// - Parameter whole: The account sees every partition, so a missing object is absent.
    /// - Parameter partial: A kind that the device refuses does not fail the load, and
    ///   `View.refused` has it.
    public func load(
        _ type: any TypedObject.Type, _ more: any TypedObject.Type..., follow: [String] = [], whole: Bool = false,
        partial: Bool = false
    ) async throws -> BigipAdaptor.View {
        try await load(
            kinds: ([type] + more).map { $0.kind }, follow: follow, whole: whole, partial: partial)
    }

    /// Loads objects by name, such as `load(Ltm.Pool.named("/Common/web"))`, or loads objects again.
    public func load(
        _ target: any Target, _ more: any Target..., follow: [String] = [], whole: Bool = false
    ) async throws -> BigipAdaptor.View {
        try await load(keys: ([target] + more).map(\.ref), follow: follow, whole: whole)
    }

    /// Reads the name of each object of a kind, such as `names(Ltm.Pool.self)`, without its settings. The
    /// device answers.
    public func names<Object: TypedObject>(_ type: Object.Type) async throws -> [Ref<Object>] {
        try await names(kind: type.kind).map { Ref($0.name) }
    }

    /// As ``names(_:)``, and permits a kept answer by the rule of `loadKept`.
    public func namesKept<Object: TypedObject>(_ type: Object.Type, maxAgeMilliseconds: UInt64) async throws
        -> [Ref<Object>]
    {
        try await namesKept(kind: type.kind, maxAgeMilliseconds: maxAgeMilliseconds).map { Ref($0.name) }
    }
}

extension BigipAdaptor.View {
    /// The object of a name. The one object of a kind without names needs no name. It throws
    /// `BigipError.notFound` if the device does not have the object.
    public func object<Object: TypedObject>(_ type: Object.Type, named name: String = "")
        throws(BigipError) -> Object
    {
        guard let object = try find(type, named: name) else {
            throw .notFound(BigipAdaptor.Key(kind: type.kind, name: name), on: authority)
        }
        return object
    }

    /// The object of a name, or nil if the device does not have it.
    public func find<Object: TypedObject>(_ type: Object.Type, named name: String = "")
        throws(BigipError) -> Object?
    {
        try present(BigipAdaptor.Key(kind: type.kind, name: name)).map { Object(view: self, observation: $0) }
    }

    /// Each object of a kind. An empty array is a proof that the device has none.
    public func all<Object: TypedObject>(_ type: Object.Type) throws(BigipError) -> [Object] {
        try requireKind(type.kind)
        return observations.filter { $0.key.kind == type.kind && $0.presence != .absent }
            .map { Object(view: self, observation: $0) }
    }

    /// The object of a key, of any kind, also of a part.
    public func object(_ key: BigipAdaptor.Key) throws(BigipError) -> any BigipObject {
        guard let observation = try present(key) else { throw .notFound(key, on: authority) }
        return Catalogue.read(self, observation)
    }

    private func present(_ key: BigipAdaptor.Key) throws(BigipError) -> BigipAdaptor.Observation? {
        if let observation = self[key], observation.presence != .absent { return observation }
        try requireObject(key)
        return nil
    }
}

// The readers of the generated structs. No field starts with `_`, so none hides them.
extension TypedObject {
    private func value(_ field: String) throws(BigipError) -> BigipAdaptor.Value? {
        if case .known(let value) = fieldState(field) { return value }
        try view.requireField(ref, field)
        return nil
    }

    private func read<T>(_ field: String, _ parse: (String) -> T?) throws(BigipError) -> T? {
        guard let text = try value(field)?.plain else { return nil }
        guard let found = parse(text) else {
            throw .notRecognised("\(ref) \(field): \(text) does not fit the field")
        }
        return found
    }

    func _text(_ field: String) throws(BigipError) -> String? { try value(field)?.plain }

    func _integer(_ field: String) throws(BigipError) -> Int? { try read(field) { Int($0) } }

    func _number(_ field: String) throws(BigipError) -> NumberOrWord? { try read(field) { NumberOrWord($0) } }

    func _flag(_ field: String) throws(BigipError) -> Bool? {
        try read(field) { ["true", "yes", "enabled", "enable", "1"].contains($0.lowercased()) }
    }

    func _word<W: Word>(_ field: String) throws(BigipError) -> W? { try read(field) { W($0) } }

    // One word is a list with one item.
    private func items<T>(_ field: String, _ item: (String) -> T) throws(BigipError) -> [T]? {
        guard let value = try value(field) else { return nil }
        if case .list(let items) = value { return items.map { item($0.plain) } }
        return ["", "none"].contains(value.plain) ? [] : [item(value.plain)]
    }

    func _texts(_ field: String) throws(BigipError) -> [String]? { try items(field) { $0 } }

    func _words<W: Word>(_ field: String) throws(BigipError) -> [W]? { try items(field) { W($0) } }

    func _numbers(_ field: String) throws(BigipError) -> [NumberOrWord]? {
        try items(field) { NumberOrWord($0) }
    }

    func _values<T>(_ field: String) throws(BigipError) -> [ValueOrText<T>]? {
        try items(field) { ValueOrText($0) }
    }

    func _time(_ field: String) throws(BigipError) -> Date? {
        try read(field) { Double($0).map(Date.init(timeIntervalSince1970:)) }
    }

    func _address(_ field: String) throws(BigipError) -> Address? { try read(field) { Address($0) } }

    func _endpoint(_ field: String) throws(BigipError) -> Endpoint? { try read(field) { Endpoint($0) } }

    func _network(_ field: String) throws(BigipError) -> IPNetwork? { try read(field) { IPNetwork($0) } }

    func _probeTarget(_ field: String) throws(BigipError) -> ProbeTarget? { try read(field) { ProbeTarget($0) } }

    func _link<T: Sendable>(_ field: String) throws(BigipError) -> Link<T>? {
        try view.links(of: ref, field: field).first.map { Link(view: view, entry: $0) }
    }

    func _linkOrWord<T: Sendable>(_ field: String) throws(BigipError) -> LinkOrWord<T>? {
        if let link: Link<T> = try _link(field) { return .link(link) }
        guard let word = try _text(field), word != "none" else { return nil }
        return .word(word)
    }

    func _links<T: Sendable>(_ field: String, through: String? = nil, kind: String? = nil) throws(BigipError) -> Links<
        T
    > {
        try Links(view: view, from: ref, field: field, through: through, kind: kind)
    }

    func _monitors(_ field: String) throws(BigipError) -> MonitorRule? {
        guard let text = try _text(field) else { return nil }
        return MonitorRule(text: text, monitors: try _links(field))
    }

    func _parts<Part: TypedObject>(_ field: String) throws(BigipError) -> Parts<Part> {
        try view.requireParts(ref, field, Part.kind)
        let blocks = observation.blocks[field] ?? []
        let parts = observation.parts.map(\.observation).filter { $0.key.kind == Part.kind }
        return Parts(parts: (parts + blocks).map { Part(view: view, observation: $0) })
    }

    /// The nested blocks of a field, in the order of the device.
    func _blocks<Block: TypedObject>(_ field: String) throws(BigipError) -> [Block] {
        try view.requireParts(ref, field, Block.kind)
        return (observation.blocks[field] ?? []).map { Block(view: view, observation: $0) }
    }

    /// The one nested block of a field.
    func _block<Block: TypedObject>(_ field: String) throws(BigipError) -> Block? {
        let blocks: [Block] = try _blocks(field)
        return blocks.first
    }

    func _isPair(_ key: some TypedObject) throws(BigipError) -> Bool {
        try view.isPair(ref, key.ref, in: key.view)
    }

    func _variable(_ part: BigipAdaptor.View.VariablePart) throws(BigipError) -> VariableValue? {
        try view.readVariable(ref, part) { VariableValue(bigip_variable_get($0).pointee) }
    }

    func _permits() throws(BigipError) -> VariableRange {
        try view.readVariable(ref, .range) { VariableRange(bigip_variable_permits($0).pointee) }
    }

    func _memberEndpoint() -> Endpoint? {
        Endpoint(poolMember: name, address: observation.field("address")?.value?.plain)
    }
}

extension BigipAdaptor.Value {
    /// The text of a value, as the other bindings give it.
    var plain: String {
        switch self {
        case .text(let text), .address(let text), .endpoint(let text): text
        case .integer(let number): String(number)
        case .flag(let flag): flag ? "true" : "false"
        case .list(let items): items.map(\.plain).joined(separator: " ")
        }
    }
}

extension BigipError {
    static func notFound(_ key: BigipAdaptor.Key, on device: String) -> BigipError {
        .notFound(
            ErrorDetail(code: "bigip.view.not-found", errorClass: "not-found", message: "\(device) has no \(key)"))
    }

    static func notRecognised(_ message: String) -> BigipError {
        .invalid(ErrorDetail(code: "bigip.view.not-recognised", errorClass: "invalid", message: message))
    }
}

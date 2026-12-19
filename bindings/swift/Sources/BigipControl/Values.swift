// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import CBigip

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// A value of a field. A null is not a value: see `Field.State.null` and `Desired.null`.
public indirect enum Value: Sendable, Hashable {
    case text(String)
    case integer(Int64)
    case flag(Bool)
    case address(String)
    case endpoint(String)
    case list([Value])

    /// The text of a text, an address or an endpoint.
    public var text: String? {
        switch self {
        case .text(let s), .address(let s), .endpoint(let s): return s
        default: return nil
        }
    }

    public var integer: Int64? {
        if case .integer(let i) = self { return i }
        return nil
    }

    public var flag: Bool? {
        if case .flag(let b) = self { return b }
        return nil
    }

    public var list: [Value]? {
        if case .list(let items) = self { return items }
        return nil
    }

    /// Copies a value that the library lends. NONE is nil.
    init?(_ data: bigip_data) {
        switch Int(data.type) {
        case Int(BIGIP_DATA_TEXT): self = .text(BigipControl.text(data.text) ?? "")
        case Int(BIGIP_DATA_INTEGER): self = .integer(data.integer)
        case Int(BIGIP_DATA_FLAG): self = .flag(data.flag)
        case Int(BIGIP_DATA_ADDRESS): self = .address(BigipControl.text(data.text) ?? "")
        case Int(BIGIP_DATA_ENDPOINT): self = .endpoint(BigipControl.text(data.text) ?? "")
        case Int(BIGIP_DATA_LIST):
            let buffer = UnsafeBufferPointer(start: data.items, count: data.count)
            self = .list(buffer.map { Value($0) ?? .text("") })
        default: return nil
        }
    }
}

extension Value: ExpressibleByStringLiteral, ExpressibleByIntegerLiteral,
    ExpressibleByBooleanLiteral, ExpressibleByArrayLiteral
{
    public init(stringLiteral value: String) { self = .text(value) }
    public init(integerLiteral value: Int64) { self = .integer(value) }
    public init(booleanLiteral value: Bool) { self = .flag(value) }
    public init(arrayLiteral elements: Value...) { self = .list(elements) }
}

/// The desired state of a field in an add or a converge.
public enum Desired: Sendable, Hashable {
    case value(Value)
    /// An explicit null. Only a converge accepts it.
    case null
    /// A value that another resource gives later. Qualify refuses until a later edit gives it.
    case pending(String)
}

extension Desired: ExpressibleByStringLiteral, ExpressibleByIntegerLiteral,
    ExpressibleByBooleanLiteral
{
    public init(stringLiteral value: String) { self = .value(.text(value)) }
    public init(integerLiteral value: Int64) { self = .value(.integer(value)) }
    public init(booleanLiteral value: Bool) { self = .value(.flag(value)) }
}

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

/// One field of an observation.
public struct Field: Sendable, Hashable {
    /// The state of a field.
    public enum State: Sendable, Hashable {
        /// The field has a value.
        case known(Value)
        /// The source gave an explicit null.
        case null
        /// The source proved that the field is not set.
        case unset
        /// The source did not give the field.
        case unread
        /// A value that the catalogue does not describe, as the source wrote it.
        case opaque(String)
    }

    /// Catalogue name.
    public let name: String
    public let state: State

    /// The value of a known field, or nil.
    public var value: Value? {
        if case .known(let v) = state { return v }
        return nil
    }

    init(_ field: bigip_field) {
        name = text(field.name) ?? ""
        switch Int(field.state) {
        case Int(BIGIP_FIELD_KNOWN): state = Value(field.value).map(State.known) ?? .null
        case Int(BIGIP_FIELD_NULL): state = .null
        case Int(BIGIP_FIELD_UNSET): state = .unset
        case Int(BIGIP_FIELD_OPAQUE): state = .opaque(text(field.value.text) ?? "")
        default: state = .unread
        }
    }
}

/// The facts about one object from one source. It is a value: access does no I/O.
public struct Observation: Sendable, Hashable {
    /// Whether the object exists.
    public enum Presence: Sendable, Hashable {
        case present
        /// A read proved that the object does not exist.
        case absent
        /// No source can tell.
        case unknown
    }

    /// A part of an object, such as a member of a pool.
    public struct Part: Sendable, Hashable {
        public let name: String
        public let observation: Observation
    }

    public let key: Key
    /// Source of the facts, such as `rest` or `archive`.
    public let source: String
    public let presence: Presence
    /// Revision of the object, if the source gives one.
    public let revision: UInt64?
    /// Fields in name order.
    public let fields: [Field]
    /// Parts in order.
    public let parts: [Part]
    /// The driver of each field that another driver of the device gave, because the driver of
    /// `source` does not give it.
    public let sources: [String: String]
    /// Each field that another driver gives with a different value: each other driver and its
    /// state. The field keeps the value of the first driver in the order of the profile.
    public let differences: [String: [SourceDifference.Other]]

    /// The field of a catalogue name, or nil if the source did not give it.
    public func field(_ name: String) -> Field? {
        fields.first { $0.name == name }
    }

    /// The driver that gave a field: `source`, or another driver of the device.
    public func sourceOf(_ name: String) -> String {
        sources[name] ?? source
    }

    public subscript(field name: String) -> Field? { field(name) }

    /// The part of a name, or nil.
    public func part(_ name: String) -> Observation? {
        parts.first { $0.name == name }?.observation
    }

    init(borrowing observation: OpaquePointer, differences: [Key: [String: [SourceDifference.Other]]] = [:]) {
        let key = Key(borrowing: bigip_observation_key(observation))
        let source = text(bigip_observation_source(observation)) ?? ""
        self.key = key
        self.source = source
        self.differences = differences[key] ?? [:]
        switch bigip_observation_presence(observation) {
        case 1: presence = .present
        case 0: presence = .absent
        default: presence = .unknown
        }
        var number: UInt64 = 0
        revision = bigip_observation_revision(observation, &number) ? number : nil
        let fields = (0..<bigip_observation_field_count(observation)).compactMap { index in
            bigip_observation_field_at(observation, index).map { Field($0.pointee) }
        }
        self.fields = fields
        var sources: [String: String] = [:]
        for field in fields {
            if let driver = text(bigip_observation_field_source(observation, field.name)), driver != source {
                sources[field.name] = driver
            }
        }
        self.sources = sources
        parts = (0..<bigip_observation_part_count(observation)).compactMap { index in
            guard let part = bigip_observation_part_at(observation, index) else { return nil }
            return Part(
                name: text(bigip_observation_part_name(observation, index)) ?? "",
                observation: Observation(borrowing: part, differences: differences))
        }
    }
}

/// One field that two drivers of a device give with different values. The view keeps the value
/// of the first driver in the order of the profile.
public struct SourceDifference: Sendable, Hashable {
    /// The value of another driver.
    public struct Other: Sendable, Hashable {
        /// The other driver.
        public let source: String
        public let state: Field.State
    }

    /// The object or the part.
    public let key: Key
    /// Catalogue name of the field.
    public let field: String
    /// The value that the view keeps, or nil.
    public let kept: Field.State?
    /// The driver of the kept value.
    public let source: String
    /// The driver and the value of each other driver.
    public let others: [Other]
}

/// A loaded view. It is a value that never changes, and access does no I/O.
public struct View: Sendable, Hashable, RandomAccessCollection {
    public let authority: String
    /// Observations in key order.
    public let observations: [Observation]
    /// Each field that two drivers of the device give with different values, in key order, the
    /// parts after their object.
    public let differences: [SourceDifference]

    public var startIndex: Int { observations.startIndex }
    public var endIndex: Int { observations.endIndex }
    public subscript(position: Int) -> Observation { observations[position] }

    /// The observation of a key, or nil if the view does not have it.
    public subscript(key: Key) -> Observation? {
        observations.first { $0.key == key }
    }

    /// The keys in order.
    public var keys: [Key] { observations.map(\.key) }

    /// The view of the library, for an adoption that names the view.
    let native: RetainedView

    init(taking view: OpaquePointer) {
        native = RetainedView(handle: Handle(view, free: bigip_view_free))
        authority = text(bigip_view_authority(view)) ?? ""
        // The library gives one entry for each other driver of each field, in order: join the
        // entries of a field.
        var differences: [SourceDifference] = []
        for index in 0..<bigip_view_difference_count(view) {
            guard let entry = bigip_view_difference_at(view, index)?.pointee, let keyPointer = entry.key
            else { continue }
            let key = Key(borrowing: keyPointer)
            let field = text(entry.field) ?? ""
            let other = SourceDifference.Other(
                source: text(entry.source) ?? "",
                state: entry.other.map { Field($0.pointee).state } ?? .unread)
            if let last = differences.last, last.key == key, last.field == field {
                differences[differences.count - 1] = SourceDifference(
                    key: key, field: field, kept: last.kept, source: last.source, others: last.others + [other])
            } else {
                differences.append(SourceDifference(
                    key: key, field: field, kept: entry.kept.map { Field($0.pointee).state },
                    source: text(entry.kept_source) ?? "", others: [other]))
            }
        }
        self.differences = differences
        var byKey: [Key: [String: [SourceDifference.Other]]] = [:]
        for difference in differences {
            byKey[difference.key, default: [:]][difference.field] = difference.others
        }
        observations = (0..<bigip_view_count(view)).compactMap { index in
            bigip_view_at(view, index).map { Observation(borrowing: $0, differences: byKey) }
        }
    }
}

/// The view of the library that a view keeps. It takes no part in the equality of a view.
struct RetainedView: Sendable, Hashable {
    let handle: Handle

    static func == (lhs: RetainedView, rhs: RetainedView) -> Bool { true }
    func hash(into hasher: inout Hasher) {}
}

/// An ownership claim of one object, in the journal of the adaptor. It is a value.
public struct Claim: Sendable, Hashable {
    public let authority: String
    /// The object.
    public let key: Key
    /// The owner, such as an application.
    public let owner: String
    /// The managed fields. Empty is the full object.
    public let managed: [String]
    /// The revision at the adoption, or nil when the source gave none.
    public let revision: UInt64?
    /// The digest of the object at the adoption.
    public let digest: String
    /// Who adopted.
    public let actor: String
    /// The approval, such as a change ticket.
    public let approval: String
    /// Seconds since 1970 of the adoption.
    public let at: UInt64

    init(borrowing claim: OpaquePointer) {
        authority = text(bigip_claim_authority(claim)) ?? ""
        key = Key(borrowing: bigip_claim_key(claim))
        owner = text(bigip_claim_owner(claim)) ?? ""
        managed = (0..<bigip_claim_managed_count(claim)).compactMap { text(bigip_claim_managed_at(claim, $0)) }
        var revision: UInt64 = 0
        self.revision = bigip_claim_revision(claim, &revision) ? revision : nil
        digest = text(bigip_claim_digest(claim)) ?? ""
        actor = text(bigip_claim_actor(claim)) ?? ""
        approval = text(bigip_claim_approval(claim)) ?? ""
        at = bigip_claim_at(claim)
    }

    /// The claim of each entry, nil for an object without one. Frees the claims.
    static func taking(_ claims: OpaquePointer) -> [Claim?] {
        defer { bigip_claims_free(claims) }
        return (0..<bigip_claims_count(claims)).map { index in
            bigip_claims_at(claims, index).map { Claim(borrowing: $0) }
        }
    }
}

/// One change of a preview.
public struct Change: Sendable, Hashable {
    /// Catalogue kind of the object.
    public let kind: String
    /// Full name of the object.
    public let name: String
    /// Path of the field.
    public let path: [String]
    /// Such as `managed_change`, `pending` or `no_change`.
    public let classification: String
    /// Value before the change.
    public let before: Value?
    /// Edit: `set`, `clear`, `pending`, `secret` and others.
    public let operation: String
    /// Value of the edit. A secret has no value here.
    public let value: Value?

    init(_ change: bigip_change) {
        kind = text(change.kind) ?? ""
        name = text(change.name) ?? ""
        path = UnsafeBufferPointer(start: change.path, count: change.path_count).map {
            text($0) ?? ""
        }
        classification = text(change.classification) ?? ""
        before = Value(change.before)
        operation = text(change.operation) ?? ""
        value = Value(change.value)
    }
}

/// A preview: the changes, the units and the blockers. It is a value.
public struct Preview: Sendable {
    /// Digest that a stored preview and an approval name.
    public let digest: String
    /// True when nothing blocks the change.
    public let isReady: Bool
    /// Whole preview as JSON: changes, units, requirements and blockers.
    public let json: String
    public let changes: [Change]
    public let blockers: [BigipError]
    /// Each step that has no inverse: code `bigip.preview.irreversible`, the reason as the message,
    /// and the target in the record. `Transaction.acceptIrreversible()` accepts them.
    public let irreversible: [BigipError]
    /// Each owner that traffic uses and that changes in place, before the switch: code
    /// `bigip.activation.in-place`, the effect as the message, and the owner in the record.
    /// `Transaction.activation(_:_:)` with `in-place` adds them.
    public let inPlace: [BigipError]
    /// The ordered groups, each in its own native transaction. Empty when one driver carries the
    /// whole change as one switch. `Transaction.acceptOrdered()` accepts them.
    public let groups: [Group]

    /// One group of an ordered plan: the driver and the keys that it changes.
    public struct Group: Sendable, Hashable {
        /// The driver, such as `rest` or `tmsh`.
        public let driver: String
        public let keys: [Key]
    }

    init(taking preview: OpaquePointer) {
        defer { bigip_preview_free(preview) }
        digest = text(bigip_preview_digest(preview)) ?? ""
        isReady = bigip_preview_ready(preview)
        json = text(bigip_preview_json(preview)) ?? "{}"
        changes = (0..<bigip_preview_change_count(preview)).compactMap { index in
            bigip_preview_change_at(preview, index).map { Change($0.pointee) }
        }
        blockers = (0..<bigip_preview_blocker_count(preview)).compactMap { index in
            bigip_preview_blocker_at(preview, index).map { BigipError(ErrorDetail(borrowing: $0)) }
        }
        irreversible = (0..<bigip_preview_irreversible_count(preview)).compactMap { index in
            bigip_preview_irreversible_at(preview, index).map { BigipError(ErrorDetail(borrowing: $0)) }
        }
        inPlace = (0..<bigip_preview_in_place_count(preview)).compactMap { index in
            bigip_preview_in_place_at(preview, index).map { BigipError(ErrorDetail(borrowing: $0)) }
        }
        groups = (0..<bigip_preview_group_count(preview)).map { index in
            Group(
                driver: text(bigip_preview_group_driver(preview, index)) ?? "",
                keys: (0..<bigip_preview_group_key_count(preview, index)).compactMap { key in
                    bigip_preview_group_key_at(preview, index, key).map { Key(borrowing: $0) }
                })
        }
    }
}

/// Says which secret a field uses, without its value.
public struct SecretToken: Sendable, Hashable {
    /// Name of the secret, or its location if there is a source.
    public var secret: String
    /// Name of the source with the location.
    public var source: String?
    /// Version of the secret. Nil lets the store select it.
    public var version: String?

    public init(_ secret: String, source: String? = nil, version: String? = nil) {
        self.secret = secret
        self.source = source
        self.version = version
    }
}

/// C memory for the arguments of one call. It frees all of it at the end of its life.
final class Arena {
    private var blocks: [UnsafeMutableRawPointer] = []

    deinit {
        for block in blocks { free(block) }
    }

    func cString(_ string: String) -> UnsafePointer<CChar> {
        let copy = strdup(string)!
        blocks.append(UnsafeMutableRawPointer(copy))
        return UnsafePointer(copy)
    }

    func optionalCString(_ string: String?) -> UnsafePointer<CChar>? {
        string.map { cString($0) }
    }

    func buffer<T>(_ items: [T]) -> UnsafePointer<T>? {
        if items.isEmpty { return nil }
        let pointer = UnsafeMutablePointer<T>.allocate(capacity: items.count)
        pointer.initialize(from: items, count: items.count)
        blocks.append(UnsafeMutableRawPointer(pointer))
        return UnsafePointer(pointer)
    }

    func bytes(_ items: [UInt8]) -> bigip_bytes {
        bigip_bytes(data: buffer(items), length: items.count)
    }

    func strings(_ items: [String]) -> UnsafePointer<UnsafePointer<CChar>?>? {
        buffer(items.map { Optional(cString($0)) })
    }

    func data(_ value: Value?) -> bigip_data {
        var data = bigip_data()
        guard let value else {
            data.type = bigip_data_type(BIGIP_DATA_NONE)
            return data
        }
        switch value {
        case .text(let s):
            data.type = bigip_data_type(BIGIP_DATA_TEXT)
            data.text = cString(s)
        case .integer(let i):
            data.type = bigip_data_type(BIGIP_DATA_INTEGER)
            data.integer = i
        case .flag(let b):
            data.type = bigip_data_type(BIGIP_DATA_FLAG)
            data.flag = b
        case .address(let s):
            data.type = bigip_data_type(BIGIP_DATA_ADDRESS)
            data.text = cString(s)
        case .endpoint(let s):
            data.type = bigip_data_type(BIGIP_DATA_ENDPOINT)
            data.text = cString(s)
        case .list(let items):
            data.type = bigip_data_type(BIGIP_DATA_LIST)
            data.items = buffer(items.map { self.data($0) })
            data.count = items.count
        }
        return data
    }

    func fields(_ fields: [String: Desired]) -> [bigip_field_value] {
        fields.keys.sorted().map { name in
            var field = bigip_field_value()
            field.name = cString(name)
            switch fields[name]! {
            case .value(let v): field.value = data(v)
            case .null: field.value = data(nil)
            case .pending(let source): field.pending = cString(source)
            }
            return field
        }
    }
}

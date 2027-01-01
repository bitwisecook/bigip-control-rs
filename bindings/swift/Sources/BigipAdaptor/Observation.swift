// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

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

    /// Object classification and any evidence from the source.
    public enum Classification: Sendable, Hashable {
        /// The observed marker identifies a system object.
        case system(Evidence)
        /// The observed marker identifies an object outside the system set.
        case user(Evidence)
        /// The observation lacks conclusive evidence.
        case unknown

        /// The marker field and its source.
        public struct Evidence: Sendable, Hashable {
            /// Catalogue name of the marker.
            public let field: String
            /// The source that supplied the marker.
            public let source: String
            /// Its observed revision, when the source reports one.
            public let revision: UInt64?
        }

        fileprivate init(_ value: bigip_classification) {
            guard let field = text(value.field), let source = text(value.source) else {
                self = .unknown
                return
            }
            let evidence = Evidence(field: field, source: source, revision: value.has_revision ? value.revision : nil)
            switch Int(value.kind) {
            case Int(BIGIP_CLASSIFICATION_SYSTEM): self = .system(evidence)
            case Int(BIGIP_CLASSIFICATION_USER): self = .user(evidence)
            default: self = .unknown
            }
        }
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
    /// Classification from the pinned observation. It is also available on projected inventory rows.
    public let classification: Classification
    /// Revision of the object, if the source gives one.
    public let revision: UInt64?
    /// Fields in name order.
    public let fields: [Field]
    /// Parts in order.
    public let parts: [Part]
    /// The nested blocks of each field, in the order of the source, such as the `explicit-proxy` of an
    /// HTTP profile. A field with one block has at most one.
    public let blocks: [String: [Observation]]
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
        classification = Classification(bigip_observation_classification(observation))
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
        var blocks: [String: [Observation]] = [:]
        var index = 0
        while let field = text(bigip_observation_block_field_at(observation, index)) {
            var found: [Observation] = []
            while let block = bigip_observation_block_at(observation, field, found.count) {
                found.append(Observation(borrowing: block, differences: differences))
            }
            blocks[field] = found
            index += 1
        }
        self.blocks = blocks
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

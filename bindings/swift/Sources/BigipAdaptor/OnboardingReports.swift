// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/// The installed Declarative Onboarding version and supported schema range.
public struct OnboardingExtension: Decodable, Equatable, Sendable {
    public let version: String
    public let schemaCurrent: String
    public let schemaMinimum: String

    private enum CodingKeys: String, CodingKey {
        case version
        case schemaCurrent = "schema_current"
        case schemaMinimum = "schema_minimum"
    }
}

/// Evidence from the named Declarative Onboarding task. The engine's success
/// is separate from checking the resulting device state.
public struct OnboardingTask: Decodable, Equatable, Sendable {
    public enum State: Decodable, Equatable, Sendable {
        case running, succeeded, failed, unknown
        /// An unfamiliar engine result. Treat it as unknown evidence.
        case unrecognised(String)

        public init(from decoder: any Decoder) throws {
            let source = try decoder.singleValueContainer().decode(String.self)
            switch source {
            case "running": self = .running
            case "succeeded": self = .succeeded
            case "failed": self = .failed
            case "unknown": self = .unknown
            default: self = .unrecognised(source)
            }
        }
    }

    public let id: String
    public let state: State
    /// The code in the task result. It can differ from the HTTP status.
    public let resultCode: UInt16?
    /// A reported rollback can be incomplete. Read the device to verify it.
    public let rolledBack: Bool
    public let messageID: String?

    private enum CodingKeys: String, CodingKey {
        case id, state
        case resultCode = "result_code"
        case rolledBack = "rolled_back"
        case messageID = "message_id"
    }
}

/// A document's scope and its possible effects, without field values.
public struct OnboardingPreview: Decodable, Equatable, Sendable {
    public struct Entry: Decodable, Equatable, Sendable {
        public let className: String
        /// The tenant entry itself has no name.
        public let name: String?
        public let properties: [String]

        private enum CodingKeys: String, CodingKey {
            case className = "class"
            case name, properties
        }
    }

    public enum History: Decodable, Equatable, Sendable {
        case empty, applied([Entry]), unknown

        private enum CodingKeys: String, CodingKey { case state, entries }

        public init(from decoder: any Decoder) throws {
            let fields = try decoder.container(keyedBy: CodingKeys.self)
            switch try fields.decode(String.self, forKey: .state) {
            case "empty": self = .empty
            case "applied": self = .applied(try fields.decode([Entry].self, forKey: .entries))
            default: self = .unknown
            }
        }
    }

    public enum Inspection: Decodable, Equatable, Sendable {
        case inspected([Entry])
        case refused(code: UInt16, reasons: [String])
        case unknown

        private enum CodingKeys: String, CodingKey { case state, entries, code, reasons }

        public init(from decoder: any Decoder) throws {
            let fields = try decoder.container(keyedBy: CodingKeys.self)
            switch try fields.decode(String.self, forKey: .state) {
            case "inspected": self = .inspected(try fields.decode([Entry].self, forKey: .entries))
            case "refused":
                self = .refused(code: try fields.decode(UInt16.self, forKey: .code),
                                reasons: try fields.decode([String].self, forKey: .reasons))
            default: self = .unknown
            }
        }
    }

    /// An effect such as creating an entry or changing a module's provision level.
    /// Only the fields for this effect are present.
    public struct SideEffect: Decodable, Equatable, Sendable {
        public let kind: String
        public let text: String
        public let className: String?
        public let name: String?
        public let count: UInt64?
        public let device: UInt64?
        public let document: UInt64?
        public let module: String?
        public let from: String?
        public let to: String?

        private enum CodingKeys: String, CodingKey {
            case className = "class"
            case kind, text, name, count, device, document, module, from, to
        }
    }

    public let requested: [Entry]
    public let previous: History
    public let observed: Inspection
    public let knownClasses: [String]
    /// `nil` means unknown. An empty array records that there are no entries to restore.
    public let possibleRestores: [Entry]?
    public let sideEffects: [SideEffect]
    public let sideEffectsKnown: Bool
    public let unknownVariables: [String]
    public let wrongVariables: [String: String]

    private enum CodingKeys: String, CodingKey {
        case requested, previous, observed
        case knownClasses = "known_classes"
        case possibleRestores = "possible_restores"
        case sideEffects = "side_effects"
        case sideEffectsKnown = "side_effects_known"
        case unknownVariables = "unknown_variables"
        case wrongVariables = "wrong_variables"
    }
}

/// The native fields that a DO document can set and the document paths
/// that have no native mapping. The report never gives secret values.
public struct OnboardingChanges: Decodable, Equatable, Sendable {
    public struct Unmapped: Decodable, Equatable, Sendable {
        public let className: String
        public let path: String

        private enum CodingKeys: String, CodingKey {
            case className = "class"
            case path
        }
    }

    public struct Field: Decodable, Equatable, Sendable {
        public enum Effect: String, Decodable, Sendable {
            case same, change, create, extra, secret, unclear

            public init(from decoder: any Decoder) throws {
                let value = try decoder.singleValueContainer().decode(String.self)
                self = Self(rawValue: value) ?? .unclear
            }
        }

        public let paths: [String]
        public var key: Key? { objectKey?.value }
        public let field: String
        public let effect: Effect
        public let reason: String?
        public let now: OnboardingFieldState?
        public let after: OnboardingFieldState?
        private let objectKey: ReportKey?

        private enum CodingKeys: String, CodingKey {
            case objectKey = "key"
            case paths, field, effect, reason, now, after
        }
    }

    public let fields: [Field]
    public let unmapped: [Unmapped]
}

/// The evidence for a native field. An unread field is separate from an
/// explicit null, an unset field, and a field absent from the report.
public enum OnboardingFieldState: Decodable, Equatable, Sendable {
    case known(OnboardingFieldValue)
    case null, unset, unread
    case opaque(OnboardingFieldValue)
    case unrecognised(String)

    private enum CodingKeys: String, CodingKey { case state, value }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        let state = try fields.decode(String.self, forKey: .state)
        switch state {
        case "known": self = .known(try fields.decode(OnboardingFieldValue.self, forKey: .value))
        case "null": self = .null
        case "unset": self = .unset
        case "unread": self = .unread
        case "opaque": self = .opaque(try fields.decode(OnboardingFieldValue.self, forKey: .value))
        default: self = .unrecognised(state)
        }
    }
}

/// A report's value. The native wire preserves large native integers as
/// text. Opaque values can include arrays or objects.
public indirect enum OnboardingFieldValue: Decodable, Equatable, Sendable {
    case null
    case flag(Bool)
    case integer(Int64)
    case unsignedInteger(UInt64)
    case number(Double)
    case text(String)
    case list([OnboardingFieldValue])
    case object([String: OnboardingFieldValue])

    public init(from decoder: any Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() { self = .null }
        else if let flag = try? value.decode(Bool.self) { self = .flag(flag) }
        else if let integer = try? value.decode(Int64.self) { self = .integer(integer) }
        else if let integer = try? value.decode(UInt64.self) { self = .unsignedInteger(integer) }
        else if let number = try? value.decode(Double.self) { self = .number(number) }
        else if let text = try? value.decode(String.self) { self = .text(text) }
        else if let list = try? value.decode([Self].self) { self = .list(list) }
        else { self = .object(try value.decode([String: Self].self)) }
    }
}

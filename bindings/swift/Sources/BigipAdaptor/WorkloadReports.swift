// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/// One workload object's reported state. Keep an unknown result distinct
/// from a confirmed absence.
public struct WorkloadObjectStatus: Decodable, Equatable, Sendable {
    public enum State: String, Decodable, Sendable {
        case available, offline, absent, unknown

        public init(from decoder: any Decoder) throws {
            let value = try decoder.singleValueContainer().decode(String.self)
            self = Self(rawValue: value) ?? .unknown
        }
    }

    public var object: Key { objectKey.value }
    public let state: State
    /// The reason evidence is unknown, or `nil` for a known state.
    public let noStatus: String?
    public let availability: String?
    public let enabled: String?
    public let reason: String?
    private let objectKey: ReportKey

    private enum CodingKeys: String, CodingKey {
        case objectKey = "object"
        case state, availability, enabled, reason
        case noStatus = "no_status"
    }
}

/// The owned Swift key of an object in a native report. The wire uses null
/// for the name of a singleton. Swift `Key` represents that as an empty name.
struct ReportKey: Decodable, Equatable, Sendable {
    let value: Key

    private enum CodingKeys: String, CodingKey { case kind, name, parent }

    init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try fields.decode(String.self, forKey: .kind)
        let name = try fields.decodeIfPresent(String.self, forKey: .name) ?? ""
        if let parent = try fields.decodeIfPresent(Self.self, forKey: .parent) {
            value = parent.value.part(kind: kind, name: name)
        } else {
            value = Key(kind: kind, name: name)
        }
    }
}

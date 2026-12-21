// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/// Device statistics joined to a configuration view, with diagnostics from the join and decoding.
public struct Statistics: Decodable, Sendable {
    public let authority: String
    public let samples: [Sample]
    public let unjoined: [Unjoined]
    public let refused: [Refused]

    /// The full catalogue identity, including the parent key of a part.
    public final class Object: Decodable, Sendable {
        public let kind: String
        public let name: String?
        public let parent: Object?
    }

    public struct Sample: Decodable, Sendable {
        public let object: Object
        public let source: String
        public let epoch: String?
        /// Signed Unix nanoseconds in decimal text, or nil when unavailable.
        public let timeUnixNanoseconds: String?
        /// Values by statistic identifier. Integer values preserve all digits.
        public let values: [String: Value]

        private enum CodingKeys: String, CodingKey {
            case object, source, epoch, values
            case timeUnixNanoseconds = "time_unix_ns"
        }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            object = try container.decode(Object.self, forKey: .object)
            source = try container.decode(String.self, forKey: .source)
            epoch = try container.decodeIfPresent(String.self, forKey: .epoch)
            timeUnixNanoseconds = try container.decodeIfPresent(String.self, forKey: .timeUnixNanoseconds)
            values = try container.decode([String: DecodedValue].self, forKey: .values).mapValues(\.value)
        }
    }

    public struct Unjoined: Decodable, Sendable {
        public let kind: String
        public let keys: [String: String]
        public let matches: [Object]
    }

    public struct Refused: Decodable, Sendable {
        public let object: Object
        public let statistic: String
        public let text: String
    }
}

private struct DecodedValue: Decodable {
    let value: Value

    init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        if let integer = try? container.decode(Int64.self) {
            value = .integer(integer)
        } else if let text = try? container.decode(String.self) {
            value = .text(text)
        } else if let flag = try? container.decode(Bool.self) {
            value = .flag(flag)
        } else {
            value = .list(try container.decode([Self].self).map(\.value))
        }
    }
}

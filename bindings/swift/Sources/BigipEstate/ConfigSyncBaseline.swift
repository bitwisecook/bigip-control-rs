// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/// The reviewed group and prior revision to match independently on its peers.
public struct ConfigSyncBaseline: Encodable, Equatable, Sendable {
    /// The exact native revision tuple. The timestamp is an opaque number.
    public struct Revision: Encodable, Equatable, Sendable {
        public let originator: String
        public let id: UInt64
        public let deviceDataID: UInt64
        public let timestamp: UInt64

        public init(originator: String, id: UInt64, deviceDataID: UInt64, timestamp: UInt64) {
            self.originator = originator
            self.id = id
            self.deviceDataID = deviceDataID
            self.timestamp = timestamp
        }

        private enum CodingKeys: String, CodingKey {
            case originator, id, timestamp
            case deviceDataID = "device_data_id"
        }
    }

    public let group: String
    public let peers: [String: String]
    public let expected: Revision

    /// Use the full device-group path and map each management authority to its full CM device name.
    public init(group: String, peers: [String: String], expected: Revision) {
        self.group = group
        self.peers = peers
        self.expected = expected
    }
}

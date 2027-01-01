// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip
import Foundation
import Synchronization

/// Decodes a provisioned, newline-framed BIG-IP log in process.
///
/// Supply bytes from the verified member in stream order. The reader serializes
/// operations and owns its native memory. Evidence batches are independent values.
public final class LogReader: Sendable {
    /// The native file selected by the host.
    public enum Source: UInt32, Sendable {
        case audit = 1
        case ltm = 2
    }

    /// The verified member and native file feeding a reader.
    public struct Origin: Equatable, Sendable {
        public let source: Source
        public let authority: String
        public let member: String
        public let version: String
        public let build: String

        public init(source: Source, authority: String, member: String, version: String, build: String) {
            self.source = source
            self.authority = authority
            self.member = member
            self.version = version
            self.build = build
        }
    }

    /// A configuration, monitor, session, or continuity signal.
    public enum Kind: UInt32, Sendable {
        case created = 1
        case modified = 2
        case deleted = 3
        case renamed = 4
        case monitorUp = 5
        case monitorDown = 6
        case monitorChecking = 7
        case monitorUnknown = 8
        case sessionEnabled = 9
        case sessionDisabled = 10
        case sessionUnknown = 11
        case interrupted = 12
        case oversizeFrame = 13
    }

    /// A hint or gap. Pool and member values are present when proved by the record.
    public struct Evidence: Equatable, Sendable {
        public let kind: Kind
        public let code: String?
        public let pool: String?
        public let member: String?
    }

    /// Owned evidence with the host's receipt time at millisecond precision.
    public struct Batch: Equatable, Sendable {
        public let origin: Origin
        public let receivedAt: Date
        public let evidence: [Evidence]
    }

    private let origin: Origin
    private let handle: Mutex<Handle?>

    /// Starts at a fresh record boundary.
    public init(origin: Origin) throws(BigipError) {
        let identity = [origin.authority, origin.member, origin.version, origin.build]
        guard identity.allSatisfy({ !$0.utf8.contains(0) }) else {
            throw BigipError.argument("a log origin field contains a NUL byte")
        }
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        var input = bigip_log_origin(
            source: origin.source.rawValue, authority: arena.cString(origin.authority),
            member: arena.cString(origin.member), version: arena.cString(origin.version),
            build: arena.cString(origin.build))
        let pointer = try make { bigip_log_reader_new(&input, $0, $1) }
        self.origin = origin
        handle = Mutex(Handle(pointer, free: bigip_log_reader_free))
    }

    /// Supplies a chunk of up to 16 KiB, producing evidence for complete records.
    /// A rejected chunk consumes no bytes.
    public func push(_ bytes: Data, receivedAt: Date) throws(BigipError) -> Batch {
        try read(receivedAt) { reader, millis, batch, error in
            bytes.withUnsafeBytes { input in
                bigip_log_reader_push(
                    reader, input.bindMemory(to: UInt8.self).baseAddress, input.count, millis, batch, error)
            }
        }
    }

    /// Discards an incomplete record and returns a gap. Resume at a fresh record boundary.
    public func interrupted(receivedAt: Date) throws(BigipError) -> Batch {
        try read(receivedAt, bigip_log_reader_interrupted)
    }

    /// Releases the native reader. Earlier batches remain usable.
    public func close() {
        handle.withLock { $0 = nil }
    }

    private func read(
        _ receivedAt: Date,
        _ operation: (OpaquePointer, UInt64, UnsafeMutablePointer<OpaquePointer?>,
                      UnsafeMutablePointer<OpaquePointer?>) -> UInt32
    ) throws(BigipError) -> Batch {
        let time = receivedAt.timeIntervalSince1970
        guard time >= 0, let millis = UInt64(exactly: (time * 1_000).rounded(.down)) else {
            throw BigipError.argument("log receipt time must be a representable Unix timestamp")
        }
        return try handle.withLock { handle throws(BigipError) in
            guard let handle else {
                throw BigipError.argument("log reader is closed")
            }
            let batch = try make { operation(handle.pointer, millis, $0, $1) }
            defer { bigip_log_batch_free(batch) }

            let count = bigip_log_batch_count(batch)
            var evidence: [Evidence] = []
            evidence.reserveCapacity(count)
            for index in 0..<count {
                var row = bigip_log_evidence()
                guard bigip_log_batch_at(batch, index, &row), let kind = Kind(rawValue: row.kind) else {
                    throw BigipError.internal(ErrorDetail(
                        code: "bigip.swift.no-handle", errorClass: "internal",
                        message: "the library returned an invalid log evidence row"))
                }
                evidence.append(Evidence(
                    kind: kind, code: text(row.code), pool: text(row.pool), member: text(row.member)))
            }
            return Batch(origin: origin, receivedAt: Date(timeIntervalSince1970: Double(millis) / 1_000),
                         evidence: evidence)
        }
    }
}

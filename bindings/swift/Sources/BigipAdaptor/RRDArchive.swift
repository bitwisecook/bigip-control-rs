// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// The authenticated source authority, physical member, running software and boot.
public struct RRDArchiveOrigin: Sendable, Hashable {
    public let authority: String
    public let member: String
    public let device: DeviceIdentity
    public let bootID: String

    public init(authority: String, member: String, device: DeviceIdentity, bootID: String) {
        self.authority = authority
        self.member = member
        self.device = device
        self.bootID = bootID
    }
}

/// A fixed appliance dataset and a positive transfer ceiling.
public struct RRDArchiveRequest: Sendable, Hashable {
    public let dataset: RRDDataset
    public let maxBytes: Int

    public init(dataset: RRDDataset, maxBytes: Int) {
        self.dataset = dataset
        self.maxBytes = maxBytes
    }
}

/// How the provider established snapshot consistency.
public enum RRDArchiveConsistency: UInt32, Sendable {
    /// An ordinary path copy or an observation with insufficient evidence.
    case unverified = 0
    /// An immutable snapshot taken consistently on the appliance.
    case immutableSnapshot = 1
    /// A descriptor held under verified coordination with the writer.
    case coordinatedRead = 2
}

/// Evidence for the exact original bytes that the provider read.
public struct RRDArchiveReceipt: Sendable, Hashable {
    public let origin: RRDArchiveOrigin
    public let dataset: RRDDataset
    public let consistency: RRDArchiveConsistency
    public let length: Int
    public let sha256: String

    public init(
        origin: RRDArchiveOrigin, dataset: RRDDataset,
        consistency: RRDArchiveConsistency, length: Int, sha256: String
    ) {
        self.origin = origin
        self.dataset = dataset
        self.consistency = consistency
        self.length = length
        self.sha256 = sha256
    }
}

/// An owned native RRD file and its verified export evidence.
public struct RRDArchive: Sendable {
    public let receipt: RRDArchiveReceipt
    public let data: Data
}

/// One opened snapshot. The SDK reads and closes it in order.
public protocol RRDArchiveStream: Sendable {
    /// Returns at most the requested number of bytes. Empty data means EOF.
    func read(upToCount maxBytes: Int) async throws -> Data
    /// Returns the observed metadata and digest after EOF.
    func receipt() async throws -> RRDArchiveReceipt
    /// Releases the snapshot and any coordination it owns.
    func close() async throws
}

/// A trusted host provider qualified for its authenticated transport and exact build.
public protocol RRDArchiveProvider: Sendable {
    /// Reads the physical source on the provider's pinned connection.
    func origin() async throws -> RRDArchiveOrigin
    /// Opens an authorised, coordinated or consistent immutable snapshot of the fixed dataset.
    func open(expected: RRDArchiveOrigin, request: RRDArchiveRequest) async throws -> any RRDArchiveStream
}

private extension RRDArchiveOrigin {
    init(copying view: bigip_rrd_origin) {
        self.init(
            authority: archiveText(view.authority), member: archiveText(view.device.member),
            device: DeviceIdentity(version: archiveText(view.device.version), build: archiveText(view.device.build)),
            bootID: archiveText(view.boot_id))
    }

    func native(in arena: Arena) -> bigip_rrd_origin {
        bigip_rrd_origin(
            authority: arena.bytes(Array(authority.utf8)),
            device: bigip_read_device(
                member: arena.bytes(Array(member.utf8)), version: arena.bytes(Array(device.version.utf8)),
                build: arena.bytes(Array(device.build.utf8))),
            boot_id: arena.bytes(Array(bootID.utf8)))
    }
}

private extension RRDDataset {
    init?(copying value: bigip_rrd_dataset) {
        switch value {
        case bigip_rrd_dataset(BIGIP_RRD_CPU): self = .cpu
        case bigip_rrd_dataset(BIGIP_RRD_MEMORY): self = .memory
        case bigip_rrd_dataset(BIGIP_RRD_THROUGHPUT): self = .throughput
        case bigip_rrd_dataset(BIGIP_RRD_CONNECTIONS): self = .connections
        default: return nil
        }
    }
}

private func archiveText(_ bytes: bigip_bytes) -> String {
    String(decoding: UnsafeBufferPointer(start: bytes.data, count: bytes.length), as: UTF8.self)
}

private final class ArchiveProviderBox: Sendable {
    let provider: any RRDArchiveProvider
    init(_ provider: any RRDArchiveProvider) { self.provider = provider }
}

// The C ABI borrows the box and each output on this worker thread. Only Swift
// values cross into the program's async callbacks.
private func archiveOriginTrampoline(_ context: UnsafeMutableRawPointer?, _ output: OpaquePointer?) -> Bool {
    guard let context, let output, bigip_rrd_origin_active(output) else { return false }
    let provider = Unmanaged<ArchiveProviderBox>.fromOpaque(context).takeUnretainedValue().provider
    guard case .success(let origin) = callback({ try await provider.origin() }) else { return false }
    let arena = Arena()
    var view = origin.native(in: arena)
    return withExtendedLifetime(arena) { bigip_rrd_origin_set(output, &view) }
}

private func archiveCopyTrampoline(
    _ context: UnsafeMutableRawPointer?, _ expected: UnsafePointer<bigip_rrd_origin>?,
    _ dataset: bigip_rrd_dataset, _ maxBytes: Int, _ transfer: OpaquePointer?
) -> Bool {
    guard let context, let expected, let transfer, let dataset = RRDDataset(copying: dataset),
          bigip_rrd_transfer_active(transfer) else { return false }
    let provider = Unmanaged<ArchiveProviderBox>.fromOpaque(context).takeUnretainedValue().provider
    let origin = RRDArchiveOrigin(copying: expected.pointee)
    let request = RRDArchiveRequest(dataset: dataset, maxBytes: maxBytes)
    guard case .success(let stream) = callback({ try await provider.open(expected: origin, request: request) })
    else { return false }

    let result = readRRDStream(stream, maxBytes: maxBytes, into: transfer)
    let close = callback { try await stream.close() }
    guard let receipt = result, case .success = close, bigip_rrd_transfer_active(transfer),
          receipt.length >= 0 else { return false }

    let arena = Arena()
    var evidence = bigip_rrd_receipt(
        origin: receipt.origin.native(in: arena), dataset: receipt.dataset.native,
        consistency: receipt.consistency.rawValue, length: receipt.length,
        sha256: arena.bytes(Array(receipt.sha256.utf8)))
    return withExtendedLifetime(arena) { bigip_rrd_transfer_finish(transfer, &evidence) }
}

private func readRRDStream(
    _ stream: any RRDArchiveStream, maxBytes: Int, into transfer: OpaquePointer
) -> RRDArchiveReceipt? {
    var remaining = maxBytes
    while bigip_rrd_transfer_active(transfer) {
        // At the ceiling one sentinel byte distinguishes EOF from truncation.
        let limit = min(64 * 1024, max(1, remaining))
        guard case .success(let data) = callback({ try await stream.read(upToCount: limit) }),
              bigip_rrd_transfer_active(transfer) else { return nil }
        if data.isEmpty {
            return try? callback { try await stream.receipt() }.get()
        }
        // The native bounded writer records ceiling violations. Refuse an
        // overlong callback chunk even when the remaining capacity is larger.
        guard data.count <= limit || data.count > remaining else { return nil }
        let written = data.withUnsafeBytes { bytes in
            bigip_rrd_transfer_write(
                transfer, bigip_bytes(data: bytes.bindMemory(to: UInt8.self).baseAddress, length: bytes.count))
        }
        guard written, data.count <= remaining else { return nil }
        remaining -= data.count
    }
    return nil
}

private extension RRDArchive {
    init(copying archive: OpaquePointer) throws {
        let invalid = BigipError.internal(ErrorDetail(
            code: "bigip.swift.rrd-archive", errorClass: "internal",
            message: "the native reader returned an invalid RRD archive"))
        var info = bigip_rrd_receipt()
        guard bigip_rrd_archive_receipt(archive, &info), let dataset = RRDDataset(copying: info.dataset),
              let consistency = RRDArchiveConsistency(rawValue: info.consistency) else { throw invalid }
        let bytes = bigip_rrd_archive_bytes(archive)
        guard let start = bytes.data, bytes.length == info.length, bytes.length > 0 else { throw invalid }
        receipt = RRDArchiveReceipt(
            origin: RRDArchiveOrigin(copying: info.origin), dataset: dataset,
            consistency: consistency, length: info.length, sha256: archiveText(info.sha256))
        data = Data(bytes: start, count: bytes.length)
    }
}

extension Device {
    /// Exports the original RRD database through an explicitly qualified provider.
    /// Cancelling the task stops publication and closes an opened stream after
    /// the provider's in-flight callback returns. Bound the provider's own I/O.
    public func rrdArchive(
        _ request: RRDArchiveRequest, expected: RRDArchiveOrigin, provider: any RRDArchiveProvider
    ) async throws -> RRDArchive {
        try Task.checkCancellation()
        guard request.maxBytes > 0 else {
            throw BigipError.argument("RRD archive maxBytes must be positive")
        }
        let device = handle
        do {
            let result = try await offThePool { call in
                let box = ArchiveProviderBox(provider)
                let arena = Arena()
                var origin = expected.native(in: arena)
                var callbacks = bigip_rrd_provider(
                    context: Unmanaged.passUnretained(box).toOpaque(),
                    origin: archiveOriginTrampoline, copy: archiveCopyTrampoline)
                defer { withExtendedLifetime((device, box, arena)) {} }
                let archive = try make {
                    bigip_device_rrd_archive(
                        device.pointer, &origin, request.dataset.native, request.maxBytes, &callbacks, call, $0, $1)
                }
                defer { bigip_rrd_archive_free(archive) }
                return try RRDArchive(copying: archive)
            }
            try Task.checkCancellation()
            return result
        } catch {
            try Task.checkCancellation()
            throw error
        }
    }
}

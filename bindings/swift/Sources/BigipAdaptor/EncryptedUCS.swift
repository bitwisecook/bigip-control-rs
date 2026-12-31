// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// A previously acknowledged encrypted UCS on a reviewed physical member.
public struct EncryptedUCSRequest: Sendable, Hashable {
    /// The physical member ID, including its `machineId:` or `baseMac:` prefix.
    public let member: String
    public let software: DeviceIdentity
    public let name: String
    public let size: UInt64
    public let sha256: String

    public init(member: String, software: DeviceIdentity, name: String, size: UInt64, sha256: String) {
        self.member = member
        self.software = software
        self.name = name
        self.size = size
        self.sha256 = sha256
    }
}

/// Identifies the physical member and verified bytes delivered into staging.
public struct EncryptedUCSReceipt: Sendable, Hashable {
    public let member: String
    public let software: DeviceIdentity
    public let size: UInt64
    public let sha256: String
}

/// Caller-owned private output. Each write must consume the entire part or throw.
public struct EncryptedUCSStaging: Sendable {
    fileprivate let write: @Sendable (Data) throws -> Void
    fileprivate let flush: @Sendable () throws -> Void

    /// The SDK calls these closures serially on its native wait thread.
    /// Flush runs only after the archive and member have been verified.
    public init(
        write: @escaping @Sendable (Data) throws -> Void,
        flush: @escaping @Sendable () throws -> Void
    ) {
        self.write = write
        self.flush = flush
    }

    /// Writes and synchronizes a private file. The caller owns its lifetime.
    public init(file: FileHandle) {
        self.init(write: { try file.write(contentsOf: $0) }, flush: { try file.synchronize() })
    }
}

/// Local to one blocking call whose native callbacks run on its calling thread.
private final class UCSWriter {
    let output: EncryptedUCSStaging
    private(set) var error: (any Error)?

    init(_ output: EncryptedUCSStaging) { self.output = output }

    func run(_ action: () throws -> Void) -> Bool {
        do {
            try action()
            return true
        } catch {
            self.error = error
            return false
        }
    }
}

private func writeUCSPart(_ context: UnsafeMutableRawPointer?, _ part: bigip_bytes) -> Bool {
    guard let context, let data = part.data, part.length > 0 else { return false }
    let writer = Unmanaged<UCSWriter>.fromOpaque(context).takeUnretainedValue()
    return writer.run { try writer.output.write(Data(bytes: data, count: part.length)) }
}

private func flushUCS(_ context: UnsafeMutableRawPointer?) -> Bool {
    guard let context else { return false }
    let writer = Unmanaged<UCSWriter>.fromOpaque(context).takeUnretainedValue()
    return writer.run { try writer.output.flush() }
}

private func ucsText(_ bytes: bigip_bytes) -> String {
    String(decoding: UnsafeBufferPointer(start: bytes.data, count: bytes.length), as: UTF8.self)
}

extension Device {
    /// Streams an encrypted UCS from the verified REST member into private staging.
    ///
    /// Publish only after receiving the receipt and successfully closing the output.
    /// On failure, discard staged bytes. An in-progress staging callback must return
    /// before cancellation can complete.
    public func downloadEncryptedUCS(
        _ request: EncryptedUCSRequest, maxBytes: UInt64,
        into staging: EncryptedUCSStaging, timeoutMilliseconds: UInt32 = 0
    ) async throws -> EncryptedUCSReceipt {
        try Task.checkCancellation()
        guard !request.name.utf8.contains(0), !request.sha256.utf8.contains(0) else {
            throw BigipError.argument("UCS names and digests must not contain a NUL byte")
        }
        let device = handle
        do {
            let result = try await offThePool(timeoutMilliseconds: timeoutMilliseconds) { call in
                let arena = Arena()
                let writer = UCSWriter(staging)
                defer { withExtendedLifetime((device, arena, writer)) {} }

                let member = bigip_read_device(
                    member: arena.bytes(Array(request.member.utf8)),
                    version: arena.bytes(Array(request.software.version.utf8)),
                    build: arena.bytes(Array(request.software.build.utf8)))
                var native = bigip_encrypted_ucs_request(
                    device: member, name: arena.cString(request.name),
                    sha256: arena.cString(request.sha256), size: request.size)
                var output = bigip_ucs_writer(
                    context: Unmanaged.passUnretained(writer).toOpaque(), write: writeUCSPart, flush: flushUCS)
                let receipt: OpaquePointer
                do {
                    receipt = try make {
                        bigip_device_download_encrypted_ucs(device.pointer, &native, maxBytes, &output, call, $0, $1)
                    }
                } catch {
                    throw writer.error ?? error
                }
                defer { bigip_ucs_receipt_free(receipt) }
                var info = bigip_ucs_receipt_info()
                guard bigip_ucs_receipt_get_info(receipt, &info) else {
                    throw BigipError.internal(ErrorDetail(
                        code: "bigip.swift.ucs-receipt", errorClass: "internal", message: "Invalid native UCS receipt"))
                }
                return EncryptedUCSReceipt(
                    member: ucsText(info.device.member),
                    software: DeviceIdentity(version: ucsText(info.device.version), build: ucsText(info.device.build)),
                    size: info.size, sha256: ucsText(info.sha256))
            }
            try Task.checkCancellation()
            return result
        } catch {
            try Task.checkCancellation()
            throw error
        }
    }
}

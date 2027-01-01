// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Synchronization
import Testing

private enum TransferFailure: Error { case unexpectedRequest, refusedWrite, refusedFlush }

private enum UCSCase: CaseIterable {
    case verified, refusedWrite, refusedFlush, changedDigest
}

private actor UCSDeviceFixture {
    static let payload: [UInt8] = [0x8c] + Array("verified archive body tail".utf8)
    private(set) var downloads = 0
    let scenario: UCSCase

    init(_ scenario: UCSCase) { self.scenario = scenario }

    func reply(_ request: Request) throws -> Response {
        guard request.method == "GET" else { throw TransferFailure.unexpectedRequest }
        let body: String
        switch request.target {
        case "/mgmt/tm/auth/user/ucs-reader":
            body = #"{"partitionAccess":[{"name":"all-partitions","role":"admin"}]}"#
        case "/mgmt/tm/sys/version":
            body = #"{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}}}}}}"#
        case "/mgmt/tm/cm/device":
            body = #"{"items":[{"selfDevice":true,"machineId":"edge"}]}"#
        case "/mgmt/shared/file-transfer/ucs-downloads/reviewed.ucs":
            downloads += 1
            let range = request.headers.first { $0.name.lowercased() == "content-range" }?.value
            if downloads == 1, range == "0-26/0" {
                return Response(status: 200, headers: [Header("Content-Range", "0-21/27")],
                                body: Array(Self.payload.prefix(22)))
            }
            if downloads == 2, range == "22-26/0" {
                let tail = scenario == .changedDigest ? Array(" fail".utf8) : Array(Self.payload.suffix(5))
                return Response(status: 200, headers: [Header("Content-Range", "22-26/27")], body: tail)
            }
            throw TransferFailure.unexpectedRequest
        default:
            throw TransferFailure.unexpectedRequest
        }
        return Response(status: 200, body: Array(body.utf8))
    }
}

private struct StagedUCS {
    var bytes: [UInt8] = []
    var flushes = 0
}

@Test(arguments: UCSCase.allCases)
private func swiftStreamsEncryptedUCS(_ scenario: UCSCase) async throws {
    let fixture = UCSDeviceFixture(scenario)
    let connection = try Connection.exchange(verifiesTLS: true) { try await fixture.reply($0) }
        .withAccount("ucs-reader")
    let adaptor = try await Adaptor.open(["east": try RestDriver(connection)])
    let device = try adaptor.device("east")
    let request = EncryptedUCSRequest(
        member: "machineId:edge", software: DeviceIdentity(version: "21.1.0.4", build: "0.0.3"),
        name: "reviewed.ucs", size: 27,
        sha256: "eeabad3075bbd3baa0bfbc6dcba564f18bcb41a8d4bbdcb06118ec0d3d74d9c8")
    let staged = Mutex(StagedUCS())
    let writer = EncryptedUCSStaging(write: { part in
        if scenario == .refusedWrite { throw TransferFailure.refusedWrite }
        staged.withLock { $0.bytes.append(contentsOf: part) }
    }, flush: {
        staged.withLock { $0.flushes += 1 }
        if scenario == .refusedFlush { throw TransferFailure.refusedFlush }
    })

    switch scenario {
    case .verified:
        let receipt = try await device.downloadEncryptedUCS(request, maxBytes: 27, into: writer)
        #expect(receipt.member == request.member && receipt.software == request.software)
        #expect(receipt.sha256 == request.sha256 && receipt.size == request.size)
        #expect(staged.withLock { $0.bytes } == UCSDeviceFixture.payload)
    case .refusedWrite:
        await #expect(throws: TransferFailure.refusedWrite) {
            try await device.downloadEncryptedUCS(request, maxBytes: 27, into: writer)
        }
    case .refusedFlush:
        await #expect(throws: TransferFailure.refusedFlush) {
            try await device.downloadEncryptedUCS(request, maxBytes: 27, into: writer)
        }
    case .changedDigest:
        await #expect(throws: BigipError.self) {
            try await device.downloadEncryptedUCS(request, maxBytes: 27, into: writer)
        }
    }
    #expect(await fixture.downloads == (scenario == .refusedWrite ? 1 : 2))
    let flushed = scenario == .verified || scenario == .refusedFlush
    #expect(staged.withLock { $0.flushes } == (flushed ? 1 : 0))
}

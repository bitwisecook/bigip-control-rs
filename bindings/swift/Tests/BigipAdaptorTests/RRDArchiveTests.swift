// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation
import Testing

private let image = Data([82, 82, 68, 0, 48, 48, 48, 51, 0] + Array(0..<20))
private let imageDigest = "426a1a2101980f1708db0575d1a7d93ed009572237a483521f4f2487061bfb6c"
private let source = RRDArchiveOrigin(
    authority: "east", member: "lab", device: DeviceIdentity(version: "21.1.0", build: "0.0.4"), bootID: "boot-a")
private let request = RRDArchiveRequest(dataset: .cpu, maxBytes: image.count)

private func archiveEvidence(
    digest: String = imageDigest, dataset: RRDDataset = .cpu,
    consistency: RRDArchiveConsistency = .coordinatedRead
) -> RRDArchiveReceipt {
    RRDArchiveReceipt(origin: source, dataset: dataset, consistency: consistency, length: image.count, sha256: digest)
}

private struct PrivateFailure: Error, CustomStringConvertible {
    let description = "private provider detail"
}

private actor ArchiveStream: RRDArchiveStream {
    let bytes: Data
    let evidence: RRDArchiveReceipt
    let firstRead: (@Sendable () async throws -> Void)?
    let failClose: Bool
    private var offset = 0

    private(set) var limits: [Int] = []
    private(set) var receipts = 0
    private(set) var closes = 0

    init(
        bytes: Data = image, evidence: RRDArchiveReceipt = archiveEvidence(),
        firstRead: (@Sendable () async throws -> Void)? = nil, failClose: Bool = false
    ) {
        self.bytes = bytes
        self.evidence = evidence
        self.firstRead = firstRead
        self.failClose = failClose
    }

    func read(upToCount maxBytes: Int) async throws -> Data {
        limits.append(maxBytes)
        if limits.count == 1 { try await firstRead?() }
        let end = offset + min(bytes.count - offset, min(maxBytes, 7))
        let data = bytes.subdata(in: offset..<end)
        offset = end
        return data
    }

    func receipt() async throws -> RRDArchiveReceipt {
        receipts += 1
        return evidence
    }

    func close() async throws {
        closes += 1
        if failClose { throw PrivateFailure() }
    }
}

private actor ArchiveProvider: RRDArchiveProvider {
    let stream: ArchiveStream
    let last: RRDArchiveOrigin
    private(set) var origins = 0
    private(set) var openedFor: RRDArchiveOrigin?
    private(set) var openedRequest: RRDArchiveRequest?

    init(stream: ArchiveStream, last: RRDArchiveOrigin = source) {
        self.stream = stream
        self.last = last
    }

    func origin() async throws -> RRDArchiveOrigin {
        origins += 1
        return origins == 1 ? source : last
    }

    func open(expected: RRDArchiveOrigin, request: RRDArchiveRequest) async throws -> any RRDArchiveStream {
        openedFor = expected
        openedRequest = request
        return stream
    }
}

private func archiveDevice() async throws -> Device {
    let driver = try RestDriver(.exchange { _ in
        Issue.record("raw RRD attempted to use the device driver")
        return Response(status: 500, headers: [], body: [])
    })
    let adaptor = try await Adaptor.open(["east": driver])
    return try adaptor.device("east")
}

private func archiveError(_ body: () async throws -> RRDArchive) async -> BigipError? {
    do {
        _ = try await body()
        Issue.record("the archive was unexpectedly published")
        return nil
    } catch let error as BigipError {
        return error
    } catch {
        Issue.record("unexpected error: \(error)")
        return nil
    }
}

@Test func swiftRawRRDReturnsOwnedDataAndTypedEvidence() async throws {
    let stream = ArchiveStream()
    let provider = ArchiveProvider(stream: stream)
    let archive: RRDArchive
    do {
        let device = try await archiveDevice()
        archive = try await device.rrdArchive(request, expected: source, provider: provider)
    }
    #expect(archive.data == image)
    #expect(archive.receipt == archiveEvidence())
    #expect(await provider.openedFor == source)
    #expect(await provider.openedRequest == request)
    #expect(await provider.origins == 2)
    #expect(await stream.limits.last == 1)
    #expect(await stream.receipts == 1)
    #expect(await stream.closes == 1)
}

@Test func swiftRawRRDRefusesInvalidScopeBeforeProviderAdmission() async throws {
    let device = try await archiveDevice()
    let provider = ArchiveProvider(stream: ArchiveStream())
    let wrong = RRDArchiveOrigin(authority: "west", member: source.member, device: source.device, bootID: source.bootID)
    let error = await archiveError {
        try await device.rrdArchive(request, expected: wrong, provider: provider)
    }
    #expect(error?.detail.code == "bigip.device.identity-changed")
    let zero = RRDArchiveRequest(dataset: .cpu, maxBytes: 0)
    await #expect(throws: BigipError.self) {
        _ = try await device.rrdArchive(zero, expected: source, provider: provider)
    }
    #expect(await provider.origins == 0)
    #expect(await provider.openedRequest == nil)
}

@Test func swiftRawRRDRefusesInvalidOrChangedEvidenceAndCloses() async throws {
    let device = try await archiveDevice()
    let otherBoot = RRDArchiveOrigin(
        authority: source.authority, member: source.member, device: source.device, bootID: "boot-b")
    let badMarker = Data([88]) + image.dropFirst()
    let cases: [(ArchiveStream, RRDArchiveOrigin, String)] = [
        (ArchiveStream(bytes: image + Data([99])), source, "bigip.rrd.archive-size"),
        (ArchiveStream(evidence: archiveEvidence(digest: String(repeating: "0", count: 64))),
            source, "bigip.rrd.archive-receipt"),
        (ArchiveStream(evidence: archiveEvidence(dataset: .memory)), source, "bigip.rrd.archive-receipt"),
        (ArchiveStream(evidence: archiveEvidence(consistency: .unverified)), source, "bigip.rrd.archive-receipt"),
        (ArchiveStream(bytes: badMarker, evidence: archiveEvidence(
            digest: "29da74be0fac53c275ab7a2dee40831eff5645098fcc7ec8d1381433410e5054")),
            source, "bigip.rrd.archive-receipt"),
        (ArchiveStream(), otherBoot, "bigip.device.identity-changed"),
    ]
    for (stream, last, expected) in cases {
        let provider = ArchiveProvider(stream: stream, last: last)
        let error = await archiveError { try await device.rrdArchive(request, expected: source, provider: provider) }
        #expect(error?.detail.code == expected)
        #expect(await stream.closes == 1)
    }
}

@Test func swiftRawRRDProviderFailuresAreTypedAndCloseExactlyOnce() async throws {
    let device = try await archiveDevice()
    let cases = [ArchiveStream(firstRead: { throw PrivateFailure() }), ArchiveStream(failClose: true)]
    for stream in cases {
        let provider = ArchiveProvider(stream: stream)
        let error = await archiveError { try await device.rrdArchive(request, expected: source, provider: provider) }
        #expect(error?.detail.code == "bigip.rrd.archive-provider")
        #expect(error?.description.contains("private provider detail") == false)
        #expect(await stream.closes == 1)
    }
}

@Test func swiftRawRRDCancellationDiscardsLateBytesAndCloses() async throws {
    let device = try await archiveDevice()
    let (entered, entrance) = AsyncStream<Void>.makeStream()
    let (release, latch) = AsyncStream<Void>.makeStream()
    let stream = ArchiveStream(firstRead: {
        entrance.yield(())
        _ = await release.first { _ in true }
    })
    let provider = ArchiveProvider(stream: stream)
    let task = Task {
        defer { entrance.finish() }
        return try await device.rrdArchive(request, expected: source, provider: provider)
    }
    defer { latch.finish() }
    let ready: Void? = await entered.first { _ in true }
    try #require(ready != nil)
    task.cancel()
    latch.yield(())
    await #expect(throws: CancellationError.self) { _ = try await task.value }
    #expect(await stream.limits.count == 1)
    #expect(await stream.receipts == 0)
    #expect(await stream.closes == 1)

    let untouched = ArchiveProvider(stream: ArchiveStream())
    let before = Task {
        withUnsafeCurrentTask { $0?.cancel() }
        return try await device.rrdArchive(request, expected: source, provider: untouched)
    }
    await #expect(throws: CancellationError.self) { _ = try await before.value }
    #expect(await untouched.origins == 0)
}

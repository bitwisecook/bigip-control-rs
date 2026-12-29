// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipTransport
import Synchronization
import Testing

private func readCertificateExpiry(status: UInt16 = 200, body: String) async throws -> CertificateExpiryInventory {
    let calls = Counter()
    let connection = try Connection.exchange { request in
        #expect(request.method == "GET")
        #expect(request.target.split(separator: "?").first == "/mgmt/tm/sys/file/ssl-cert")
        calls.value.add(1, ordering: .relaxed)
        return Response(status: status, headers: [Header("Content-Type", "application/json")], body: Array(body.utf8))
    }
    let adaptor = try await Adaptor.open(["east-a": try RestDriver(connection)])
    let device = try adaptor.device("east-a")
    let view = try await device.load(kinds: ["sys/file/ssl-cert"], whole: true, partial: true)
    let before = calls.value.load(ordering: .relaxed)
    let inventory = try view.certificateExpiryInventory()
    #expect(before > 0)
    #expect(calls.value.load(ordering: .relaxed) == before)
    return inventory
}

@Suite struct CertificateExpiryTests {
    @Test func copiesFileEvidenceAndExactTimestamps() async throws {
        let inventory = try await readCertificateExpiry(body: """
            {"items":[
                {"fullPath":"/Common/early.crt","name":"early.crt","partition":"Common","expirationDate":-1},
                {"fullPath":"/Common/future.crt","name":"future.crt","partition":"Common","expirationDate":2147483648},
                {"fullPath":"/Common/invalid.crt","name":"invalid.crt","partition":"Common","expirationDate":"soon"},
                {"fullPath":"/Common/unknown.crt","name":"unknown.crt","partition":"Common","expirationDate":null}
            ]}
            """)
        #expect(inventory.authority == "east-a")
        #expect(inventory.complete)
        #expect(inventory.refusal == nil)
        #expect(try #require(inventory.readAt).seconds > 0)
        #expect(inventory.files.map(\.key.name) == [
            "/Common/early.crt", "/Common/future.crt", "/Common/invalid.crt", "/Common/unknown.crt",
        ])
        #expect(inventory.files.allSatisfy { $0.key.kind == "sys/file/ssl-cert" })
        let times = inventory.files.compactMap { file -> CertificateExpiryInventory.Timestamp? in
            if case let .expires(time) = file.expiry { return time }
            return nil
        }
        #expect(times.map(\.seconds) == [-1, 2_147_483_648])
        #expect(times.map(\.nanoseconds) == [0, 0])
        #expect(inventory.files[2].expiry == .invalid)
        #expect(inventory.files[3].expiry == .missing)
    }

    @Test func distinguishesAnEmptyInventoryFromRefusedCoverage() async throws {
        let empty = try await readCertificateExpiry(body: #"{"items":[]}"#)
        #expect(empty.complete)
        #expect(empty.files.isEmpty)
        #expect(empty.refusal == nil)

        let refused = try await readCertificateExpiry(
            status: 403, body: #"{"code":403,"message":"Certificate list refused"}"#)
        #expect(!refused.complete)
        #expect(refused.files.isEmpty)
        #expect(refused.refusal?.errorClass == "denied")
        #expect(refused.refusal?.code.isEmpty == false)
    }
}

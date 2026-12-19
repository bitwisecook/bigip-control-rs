// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Adoption: a claim in the journal, with no write, that blocks another owner. It mirrors
// bindings/python/tests/adaptor/test_adopt.py.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation
import Testing

func adopt(_ device: Device, _ key: Key, owner: String = "shop", expected: View? = nil) async throws -> [Claim] {
    try await device.adopt([key], owner: owner, managed: ["members"], actor: "ops", approval: "CHG-1",
                           expected: expected)
}

func errorClass(of body: () async throws -> Void) async -> String? {
    do {
        try await body()
        return nil
    } catch let error as BigipError {
        return error.detail.errorClass
    } catch {
        return "\(type(of: error))"
    }
}

@Suite struct AdoptTests {
    @Test func anAdoptionIsAClaimInTheJournalAndWritesNothing() async throws {
        let lab = try fixture()
        let journal = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: journal) }
        let providers = Providers.journal(journal.path)
        let device = try await Adaptor.open(["east-a": try RestDriver(.fixture(lab))], providers: providers)
            .device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let review = try await device.load(keys: [key])
        let claims = try await adopt(device, key, expected: review)
        let claim = try #require(claims.first)
        #expect(claims.count == 1)
        #expect(claim.authority == "east-a" && claim.key == key && claim.owner == "shop")
        #expect(claim.managed == ["members"] && claim.actor == "ops" && claim.approval == "CHG-1")
        #expect(claim.revision != nil && !claim.digest.isEmpty && claim.at > 0)
        let later = try await Adaptor.open(["east-a": try RestDriver(.fixture(lab))], providers: providers)
            .device("east-a")
        #expect(try await later.claims([key]) == [claim])
        #expect(lab.writes == 0)
    }

    @Test func aClaimBlocksAnotherOwnerUntilItIsRelinquished() async throws {
        let lab = try fixture()
        let device = try await openFixture(lab).device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        _ = try await adopt(device, key)
        for owner in [nil, "billing"] as [String?] {
            let tx = try device.transaction(owner: owner)
            try tx.set(key, ["members", web1, "ratio"], to: 5)
            try await tx.load()
            #expect(try tx.preview().blockers.map(\.code) == ["bigip.ownership.other"])
            #expect(await code { _ = try await tx.commit() } == "bigip.ownership.other")
            #expect(await errorClass { _ = try await tx.commit() } == "conflict")
        }
        #expect(await code { _ = try await adopt(device, key, owner: "billing") } == "bigip.ownership.other")
        #expect(lab.writes == 0)

        let tx = try device.transaction(owner: "shop")
        try tx.set(key, ["members", web1, "ratio"], to: 5)
        #expect(try await tx.commit().committed)
        #expect(lab.ratio(pool: pool, member: web1) == 5)

        let gone = try await device.relinquish([key], owner: "shop", actor: "ops", approval: "CHG-2")
        #expect(gone.map(\.owner) == ["shop"])
        #expect(try await device.claims([key]) == [nil])
        #expect(await code {
            _ = try await device.relinquish([key], owner: "shop", actor: "ops", approval: "CHG-2")
        } == "bigip.ownership.none")
    }

    @Test func anAdoptionNeedsTheObjectAsReviewed() async throws {
        let lab = try fixture()
        let device = try await openFixture(lab).device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let review = try await device.load(keys: [key])
        let tx = try device.transaction()
        try tx.set(key, ["members", web1, "ratio"], to: 7)
        _ = try await tx.commit()
        #expect(await code { _ = try await adopt(device, key, expected: review) } == "bigip.adopt.changed")
        #expect(await errorClass { _ = try await adopt(device, key, expected: review) } == "stale")
        let none = try device.key(kind: "ltm/pool", path: "/P/none")
        #expect(await code {
            _ = try await device.adopt([none], owner: "shop", actor: "ops", approval: "CHG-1")
        } == "bigip.adopt.absent")
        #expect(await code {
            _ = try await device.adopt([key], owner: "shop", actor: "ops", approval: "")
        } == "bigip.adopt.invalid")
    }
}

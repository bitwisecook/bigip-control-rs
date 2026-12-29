// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Caches and lists of drivers in Swift, over the fixture device.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipEstate
import BigipTransport
import Foundation
import Synchronization
import Testing

private let hour: UInt64 = 3_600_000
private let checkout = Key(kind: "ltm/pool", name: pool)

private func opened(_ driver: AdaptorDriver) async throws -> Device {
    try await Adaptor.open(drivers: ["east-a": driver]).device("east-a")
}

private func commit(_ device: Device, ratio: Int64) async throws -> Outcome {
    let tx = try device.transaction()
    try tx.set(checkout, ["members", web1, "ratio"], to: .integer(ratio))
    return try await tx.commit()
}

/// A change by another program, which the caches of this one do not see.
private func changeElsewhere(_ lab: FixtureDevice, ratio: Int64) async throws {
    _ = try await commit(opened(RestDriver(.fixture(lab))), ratio: ratio)
}

private func ratio(_ view: View) -> Int64? {
    guard
        case .integer(let ratio) = view[checkout]?.parts.first(where: { $0.name == web1 })?
            .observation.field("ratio")?.value
    else { return nil }
    return ratio
}

private func ratio(_ device: Device, maxAge: UInt64 = hour) async throws -> Int64? {
    ratio(try await device.loadKept(keys: [checkout], maxAgeMilliseconds: maxAge))
}

@Suite struct CacheTests {
    @Test func aKeptAnswerServesALoad() async throws {
        let lab = try fixture()
        let exchange = ForwardingExchange(device: lab)
        let device = try await opened(CachedDriver(RestDriver(.exchange(exchange)), maxAgeMilliseconds: hour))
        let start = Date().addingTimeInterval(-0.001)
        _ = try await device.loadKept(keys: [checkout], maxAgeMilliseconds: hour)
        let answered = Date()
        let requests = exchange.calls.value.load(ordering: .relaxed)
        try await changeElsewhere(lab, ratio: 5)

        let view = try await device.loadKept(keys: [checkout], maxAgeMilliseconds: hour)
        #expect(ratio(view) == 2)
        #expect(exchange.calls.value.load(ordering: .relaxed) == requests)
        let read = try #require(view.readAt)
        #expect(read >= start && read <= answered)
        let caches = try device.caches()
        let cache = try #require(caches.first)
        #expect(caches.count == 1 && cache.entries > 0 && cache.bytes > 0)
        #expect(cache.hits > 0 && cache.misses > 0 && cache.writes == 0)

        // With no age the device answers, and the cache keeps the new answer.
        #expect(try await ratio(device, maxAge: 0) == 5)
        #expect(try await ratio(device) == 5)
        try await changeElsewhere(lab, ratio: 6)
        #expect(try await ratio(device) == 5)
        try device.clearCaches()
        #expect(try device.caches().first?.entries == 0)
        #expect(try await ratio(device) == 6)
    }

    @Test func anEstateLoadWithoutAnAgeIsFresh() async throws {
        let lab = try fixture()
        let adaptor = try await Adaptor.open(
            drivers: ["east-a": CachedDriver(RestDriver(.fixture(lab)), maxAgeMilliseconds: hour)])
        let estate = try CheckedEstate(adaptor: adaptor)
        func kept() async throws -> Int64? {
            ratio(try #require(try await estate.loadKept(keys: [checkout], maxAgeMilliseconds: hour)["east-a"]).get())
        }
        #expect(try await kept() == 2)
        try await changeElsewhere(lab, ratio: 5)
        #expect(try await kept() == 2)
        #expect(ratio(try #require(try await estate.load(keys: [checkout])["east-a"]).get()) == 5)
    }

    @Test func namesComeFromTheCache() async throws {
        let exchange = ForwardingExchange(device: try fixture())
        let device = try await opened(CachedDriver(RestDriver(.exchange(exchange)), maxAgeMilliseconds: hour))
        #expect(try await device.namesKept(kind: "ltm/pool", maxAgeMilliseconds: hour) == [checkout])
        let requests = exchange.calls.value.load(ordering: .relaxed)
        #expect(try await device.namesKept(kind: "ltm/pool", maxAgeMilliseconds: hour) == [checkout])
        #expect(exchange.calls.value.load(ordering: .relaxed) == requests)
        #expect(try await device.names(kind: "ltm/pool") == [checkout])
        #expect(exchange.calls.value.load(ordering: .relaxed) > requests)
    }

    @Test func aWriteNeverUsesAKeptAnswer() async throws {
        let lab = try fixture()
        let device = try await opened(CachedDriver(RestDriver(.fixture(lab)), maxAgeMilliseconds: hour))
        let kept = try await device.loadKept(keys: [checkout], maxAgeMilliseconds: hour)
        try await changeElsewhere(lab, ratio: 5)
        #expect(try await ratio(device) == 2)

        // The value before the change is that of the device, and not the kept one.
        let tx = try device.transaction()
        try tx.set(checkout, ["members", web1, "ratio"], to: 7)
        try await tx.load()
        #expect(try tx.preview().changes.first?.before == .integer(5))

        // An adoption finds that the device changed after the kept view.
        #expect(
            await code {
                _ = try await device.adopt([checkout], owner: "shop", actor: "ops", approval: "CHG-1", expected: kept)
            } == "bigip.adopt.changed")

        // The write empties the cache.
        let outcome = try await commit(device, ratio: 7)
        #expect(try await ratio(device) == 7)

        // A revert finds a later change by another program, although the cache does not have it.
        try await changeElsewhere(lab, ratio: 9)
        #expect(try await ratio(device) == 7)
        await #expect(throws: BigipError.self) { _ = try await outcome.revert() }
        #expect(lab.ratio(pool: pool, member: web1) == 9)
    }

    @Test func aRecoveryBehindACacheReadsFromTheDevice() async throws {
        struct Lost: Error {}
        let lab = try fixture()
        let lose = Atomic<Bool>(false)
        let rest = try RestDriver(
            .exchange { request in
                let reply = try lab.answer(request)
                if request.method == "PATCH", request.target.hasPrefix("/mgmt/tm/transaction/"),
                    lose.exchange(false, ordering: .relaxed)
                {
                    throw Lost()
                }
                return reply
            })
        let adaptor = try await Adaptor.open(drivers: ["east-a": try CachedDriver(rest, maxAgeMilliseconds: hour)])
        let device = try adaptor.device("east-a")
        #expect(try await ratio(device) == 2)
        lose.store(true, ordering: .relaxed)
        await #expect(throws: BigipError.self) { _ = try await commit(device, ratio: 4) }
        let waiting = lose.load(ordering: .relaxed)
        #expect(!waiting)
        let runs = try await adaptor.recover()
        #expect(runs.count == 1 && runs.first?.state == "committed")
        #expect(try device.caches().first?.writes == 0)
        #expect(try await ratio(device) == 4)
    }

    @Test func cachesAndListsNest() async throws {
        let lab = try fixture()
        let rest = try RestDriver(.fixture(lab))
        let tmsh = try TmshDriver(.fixture(lab))
        func cached(_ driver: AdaptorDriver) throws -> AdaptorDriver {
            try CachedDriver(driver, maxAgeMilliseconds: hour, maxBytes: 1 << 20)
        }
        let trees: [(AdaptorDriver, Int)] = [
            (try cached(ListDriver([rest, tmsh])), 1),
            (try ListDriver([cached(rest), tmsh]), 1),
            (try cached(ListDriver([cached(rest), cached(tmsh)])), 3),
        ]
        for (tree, caches) in trees {
            let device = try await opened(tree)
            #expect(try device.caches().count == caches)
            _ = try await device.loadKept(keys: [checkout], maxAgeMilliseconds: hour)
            for value: Int64 in [11, 12] {
                _ = try await commit(device, ratio: value)
                #expect(try await ratio(device) == value)
            }
        }
    }

    @Test func aNameBelongsToARealDriver() async throws {
        let lab = try Connection.fixture(try fixture())
        let rest = try RestDriver(lab)
        let named = try RestDriver(lab, name: "main")
        #expect(rest.name == nil && named.name == "main")
        let view = try await opened(CachedDriver(named, maxAgeMilliseconds: hour)).load(keys: [checkout])
        #expect(view[checkout]?.source == "main")
        #expect(await code { _ = try await opened(ListDriver([rest, rest])) } == "bigip.adaptor.drivers")
        #expect(try await ratio(opened(ListDriver([rest, named]))) == 2)
    }
}

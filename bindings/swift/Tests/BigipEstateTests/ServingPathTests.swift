// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipEstate
import BigipTransport
import CBigip
import Testing

private actor ReadProbe: Exchange {
    let device: FixtureDevice
    private(set) var requests: [Request] = []

    init(_ device: FixtureDevice) { self.device = device }

    func send(_ request: Request) async throws -> Response {
        requests.append(request)
        return try device.answer(request)
    }
}

@Suite struct ServingPathTests {
    @Test func declarationSendsNothingAndTheDNSReadIdentifiesBothCohorts() async throws {
        let pool = "/P/checkout"
        let member = "/P/web1:8443"
        let blue = "/P/shop_blue"
        let green = "/P/shop_green"
        let wideIP = "/P/shop.example"
        let a = try FixtureDevice.pool(pool, members: [(member, 2)])
        let b = try FixtureDevice.pool(pool, members: [(member, 2)])
        // Use the same synthetic DNS seed as bindings/c/tests/adaptor/adaptor_test.c.
        try attempt { bigip_fixture_device_add_wide_ip(b.handle, wideIP, blue, green, $0) }
        let aProbe = ReadProbe(a)
        let bProbe = ReadProbe(b)
        let adaptor = try await Adaptor.open(drivers: [
            "east-a": try RestDriver(.exchange(aProbe)),
            "east-b": try RestDriver(.exchange(bProbe)),
        ])
        let blueCohort = ServingPath.Cohort(pool: blue, listeners: [
            .init(authority: "east-a", virtualServer: "/P/blue"),
            .init(authority: "east-b", virtualServer: "/P/blue"),
        ])
        let greenCohort = ServingPath.Cohort(pool: green, listeners: [
            .init(authority: "east-a", virtualServer: "/P/green"),
            .init(authority: "east-b", virtualServer: "/P/green"),
        ])
        let path = ServingPath(name: "shop", dnsAuthority: "east-b", wideIP: wideIP,
                               first: greenCohort, second: blueCohort)
        let aBefore = await aProbe.requests.count
        let bBefore = await bProbe.requests.count
        let estate = try CheckedEstate(adaptor: adaptor, servingPaths: [path])
        let stage = try estate.stage(release: "checkout", name: "review", authorities: ["east-a", "east-b"])
        #expect(await aProbe.requests.count == aBefore)
        #expect(await bProbe.requests.count == bBefore)

        let observations = try await stage.cohorts()
        let observed = try #require(observations.first)
        #expect(observations.count == 1)
        #expect(observed.path == "shop" && observed.dns == "east-b")
        #expect(observed.live == blueCohort && observed.idle == greenCohort)
        let aAfter = await aProbe.requests.dropFirst(aBefore)
        let bAfter = await bProbe.requests.dropFirst(bBefore)
        #expect(!bAfter.isEmpty)
        #expect(aAfter.allSatisfy { $0.method == "GET" } && bAfter.allSatisfy { $0.method == "GET" })
        #expect(a.writes == 0 && b.writes == 0)

        let unsafePath = ServingPath(name: "shop", dnsAuthority: "east-b\0other", wideIP: wideIP,
                                     first: greenCohort, second: blueCohort)
        #expect(throws: BigipError.self) { _ = try CheckedEstate(adaptor: adaptor, servingPaths: [unsafePath]) }
        #expect(await aProbe.requests.count == aBefore + aAfter.count)
        #expect(await bProbe.requests.count == bBefore + bAfter.count)
    }

    @Test func declaringAGroupIsLocalAndRequiresExplicitReceivingSaveAcceptance() async throws {
        let a = try FixtureDevice.pool("/P/checkout", members: [("/P/web1:8443", 2)])
        let b = try FixtureDevice.pool("/P/checkout", members: [("/P/web1:8443", 2)])
        let aProbe = ReadProbe(a)
        let bProbe = ReadProbe(b)
        let adaptor = try await Adaptor.open(drivers: [
            "east-a": try RestDriver(.exchange(aProbe)),
            "east-b": try RestDriver(.exchange(bProbe)),
        ])
        let estate = try CheckedEstate(adaptor: adaptor)
        let stage = try estate.stage(release: "checkout", name: "sync", authorities: ["east-a"])
        let beforeA = await aProbe.requests.count
        let beforeB = await bProbe.requests.count
        #expect(try await stage.previewSyncGroups() == "{}")
        let baseline = ConfigSyncBaseline(group: "/Common/pair", peers: ["east-a": "/Common/a", "east-b": "/Common/b"],
            expected: .init(originator: "/Common/a", id: 12, deviceDataID: 3, timestamp: 7_719_955_126_748_995_803))
        do {
            try stage.declareSyncGroup(writer: "east-a", baseline: baseline, acceptReceivingSave: false)
            Issue.record("The declaration accepted a receiving save without approval")
        } catch let error as BigipError {
            #expect(error.code == "bigip.preview.irreversible")
        }
        try stage.declareSyncGroup(writer: "east-a", baseline: baseline, acceptReceivingSave: true)
        #expect(await aProbe.requests.count == beforeA)
        #expect(await bProbe.requests.count == beforeB)
        #expect(a.writes == 0 && b.writes == 0)
    }
}

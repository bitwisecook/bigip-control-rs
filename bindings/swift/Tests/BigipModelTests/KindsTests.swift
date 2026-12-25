// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The generated structs of BigipModel, over the fixture device. It mirrors
// bindings/python/tests/model/test_kinds.py.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import BigipModel
import Testing

let pool = "/P/checkout"
let web1 = "/P/web1:8443"
let web2 = "/P/web2:8443"

func opened() async throws -> (FixtureDevice, Device) {
    let fixture = try FixtureDevice.pool(pool, members: [(web1, 2), (web2, 3)])
    let adaptor = try await Adaptor.open(["east-a": try RestDriver(.fixture(fixture))])
    return (fixture, try adaptor.device("east-a"))
}

func loaded(_ device: Device) async throws -> Ltm.Pool {
    try await device.load(Ltm.Pool.named(pool)).object(Ltm.Pool.self, named: pool)
}

func code(_ body: () throws -> Void) -> String? {
    do {
        try body()
        return nil
    } catch let error as BigipError {
        return error.code
    } catch {
        return "\(type(of: error))"
    }
}

@Suite struct KindsTests {
    @Test func aStructHasTypedProperties() async throws {
        let (_, device) = try await opened()
        let checkout = try await loaded(device)
        #expect(checkout.name == pool && checkout.kind == "ltm/pool")
        #expect(try checkout.loadBalancingMode == .roundRobin)
        #expect(try checkout.description == nil)
        #expect(try checkout.members.names == [web1, web2])
        let member = try #require(try checkout.members[web1])
        #expect(try member.ratio == 2)
        #expect(try checkout.members[web2]?.ratio == 3)
        #expect(try member.nodeLink?.name == "/P/web1")
        #expect("\(checkout)" == "ltm/pool /P/checkout")
    }

    @Test func namesAndACachedLoadKeepTheTypes() async throws {
        let fixture = try FixtureDevice.pool(pool, members: [(web1, 2)])
        let driver = try CachedDriver(RestDriver(.fixture(fixture)), maxAge: .seconds(60))
        let device = try await Adaptor.open(["east-a": driver]).device("east-a")
        #expect(try await device.names(Ltm.Pool.self) == [Ltm.Pool.named(pool)])
        _ = try await loaded(device)
        #expect(try await loaded(device).members[web1]?.ratio == 2)
        let fresh = try await device.load(Ltm.Pool.named(pool), maxAge: .zero)
        #expect(try fresh.object(Ltm.Pool.self, named: pool).members.count == 1)
        #expect(try device.caches().first?.hits ?? 0 > 0)
    }

    @Test func aFieldThatTheLoadDidNotReadIsAnErrorNotNil() async throws {
        let (_, device) = try await opened()
        let checkout = try await loaded(device)
        #expect(checkout.fieldState("traffic-acceleration-status") == .unread)
        do {
            _ = try checkout.trafficAccelerationStatus
            Issue.record("no error")
        } catch .notLoaded(let detail) {
            #expect(detail.code == "bigip.view.not-loaded")
        }
    }

    @Test func aBlockEditsAndClears() async throws {
        let (fixture, device) = try await opened()
        let tx = try device.transaction()
        try tx.edit(Ltm.Pool.named(pool)) { pool in
            pool.members["web1:8443"].ratio = 7
            pool.members[web2].ratio = nil
            #expect(pool.members[web1].ratio == 7)
        }
        #expect(try await tx.commit().committed)
        #expect(fixture.ratio(pool: pool, member: web1) == 7)
        #expect(fixture.ratio(pool: pool, member: web2) == 1)
    }

    @Test func anEditOfAPoolFieldIsInThePreview() async throws {
        // The fixture device writes only members, so this checks the preview.
        let (_, device) = try await opened()
        let tx = try device.transaction()
        try tx.edit(try await loaded(device)) { $0.description = "checkout" }
        try await tx.load()
        #expect(try tx.preview().changes.map(\.path) == [["description"]])
    }

    @Test func aWrongValueLeavesTheDraftAsItWas() async throws {
        let (_, device) = try await opened()
        let tx = try device.transaction()
        #expect(throws: BigipError.self) {
            try tx.edit(Ltm.Pool.named(pool)) { pool in
                pool.description = "checkout"
                pool.serviceDownAction = .unrecognised("explode")
            }
        }
        try await tx.load()
        #expect(try tx.preview().changes.isEmpty)
    }

    @Test func anEditTakesTypedValues() async throws {
        let (_, device) = try await opened()
        let web = Ltm.Pool.named("/P/web")
        let tx = try device.transaction()
        try tx.add(web) { pool in
            pool.loadBalancingMode = .roundRobin
            pool.serviceDownAction = .reset
            pool.monitor = .atLeast(1, of: [Ltm.MonitorHttp.named("/Common/http")])
        }
        try tx.edit(Ltm.Virtual.named("/P/shop")) { server in
            server.defaultPool = web
            server.destination = Endpoint("/P/192.0.2.1:443")
            server.source = IPNetwork("10.0.0.0/8")
        }
    }

    @Test func theKindsAndTheCatalogueAreThere() {
        #expect(Ltm.Pool.kind == "ltm/pool" && Ltm.PoolEdit.kind == "ltm/pool")
        #expect(Ltm.Pool.access == .manage)
        #expect(Catalogue.digest.hasPrefix("sha256:"))
        #expect(Catalogue.modules.contains("Ltm"))
    }
}

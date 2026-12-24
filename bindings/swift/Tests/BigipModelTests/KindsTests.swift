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

func loaded(_ device: Device) async throws -> (Key, View) {
    let key = try device.key(kind: Ltm.Pool.kind, path: pool)
    return (key, try await device.load(keys: [key]))
}

func code(of body: () throws -> Void) -> String? {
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
    @Test func aStructReadsTypedFieldsOfAnObservation() async throws {
        let (_, device) = try await opened()
        let (key, view) = try await loaded(device)
        let checkout = try Ltm.Pool(try #require(view[key]))
        #expect(checkout.name == pool)
        #expect(try checkout.loadBalancingMode == "round-robin")
        #expect(try checkout.descriptionValue == nil)
        #expect(checkout.members.keys.sorted() == [web1, web2])
        let member = try #require(checkout.members[web1])
        #expect(try member.ratio == 2)
        #expect(try checkout.members[web2]?.ratio == 3)
        #expect(try member.node == "/P/web1")
        #expect(Ltm.Pool.allIn(view) == [pool: checkout])
    }

    @Test func aFieldThatTheLoadDidNotReadIsAnErrorNotNil() async throws {
        let (_, device) = try await opened()
        let (key, view) = try await loaded(device)
        let checkout = try Ltm.Pool(try #require(view[key]))
        #expect(checkout.fieldState("traffic-acceleration-status") == .unread)
        #expect(code { _ = try checkout.trafficAccelerationStatus } == "bigip.view.not-loaded")
        do {
            _ = try checkout.trafficAccelerationStatus
        } catch .notLoaded(let detail) {
            #expect(detail.retry == "refresh")
        }
    }

    @Test func aStructRefusesAnObservationOfAnotherKind() async throws {
        let (_, device) = try await opened()
        let (key, view) = try await loaded(device)
        let observation = try #require(view[key])
        #expect(code { _ = try Ltm.Virtual(observation) } == "bigip.swift.argument")
        let tx = try device.transaction()
        #expect(code { _ = try Ltm.VirtualEdit(tx, key) } == "bigip.swift.argument")
    }

    @Test func anEditStructSetsAndClearsThroughTheTransaction() async throws {
        let (fixture, device) = try await opened()
        let key = try device.key(kind: Ltm.Pool.kind, path: pool)
        let tx = try device.transaction()
        let edit = try Ltm.PoolEdit(tx, key)
        try edit.members[web1].set(ratio: 7)
        try edit.members[web2].clearRatio()
        #expect(try await tx.commit().committed)
        #expect(fixture.ratio(pool: pool, member: web1) == 7)
        #expect(fixture.ratio(pool: pool, member: web2) == 1)
    }

    @Test func anEditOfAPoolFieldIsInThePreview() async throws {
        // The fixture device writes only members, so this checks the preview.
        let (_, device) = try await opened()
        let key = try device.key(kind: Ltm.Pool.kind, path: pool)
        let tx = try device.transaction()
        try Ltm.PoolEdit(tx, key).set(descriptionValue: "checkout")
        try await tx.load()
        #expect(try tx.preview().changes.map(\.path) == [["description"]])
    }

    @Test func theKindsAndTheCatalogueAreThere() {
        #expect(Ltm.Pool.kind == "ltm/pool" && Ltm.PoolEdit.kind == "ltm/pool")
        #expect(Ltm.Pool.access == .manage)
        #expect(Catalogue.digest.hasPrefix("sha256:"))
        #expect(Catalogue.modules.contains("Ltm"))
    }
}

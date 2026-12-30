// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Synchronization
import Testing

@Test func aRestDriverProjectsRunningInventory() async throws {
    let path = "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
        + "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0"
    let connection = try Connection.exchange { request in
        #expect(request.method == "GET")
        let body: String
        switch request.target {
        case "/mgmt/tm/sys/version":
            body = """
                {"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}
                """
        case "/mgmt/tm/cm/device":
            body = #"{"items":[{"selfDevice":true,"machineId":"lab"}]}"#
        case path:
            body = """
                {"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":1,"items":[
                    {"name":"probe","partition":"Common","fullPath":"/Common/probe","generation":12,"interval":5}]}
                """
        default:
            Issue.record("Unexpected route: \(request.target)")
            return Response(status: 404, headers: [], body: [])
        }
        return Response(status: 200, headers: [Header("Content-Type", "application/json")], body: Array(body.utf8))
    }
    let inventory = try await RestDriver(connection).inventory(InventoryRequest(
        authority: "site", kind: "ltm/monitor/http", partition: "Common",
        fields: ["interval"], pageSize: 2, maxRows: 2))
    #expect(inventory.authority == "site" && inventory.member == "machineId:lab")
    #expect(inventory.version == "21.1.0.1" && inventory.build == "0.0.26")
    #expect(inventory.readAt.timeIntervalSince1970 > 0 && inventory.observations.count == 1)
    let row = try #require(inventory.observations.first)
    #expect(row.key.name == "/Common/probe" && row.revision == 12)
    #expect(row.fields.count == 1 && row.field("interval")?.state == .known(.integer(5)))
}

@Test func aRestDriverAssemblesOneInventorySnapshot() async throws {
    let partition = "&%24filter=partition%20eq%20Common"
    let pools = "/mgmt/tm/ltm/pool?%24select=description%2CfullPath%2Cgeneration%2Cname%2Cpartition"
        + partition + "&%24top=2&%24skip=0"
    let listeners = "/mgmt/tm/ltm/virtual?%24select=destination%2CfullPath%2Cgeneration%2Cname%2Cpartition%2Cpool"
        + partition + "&%24top=3&%24skip=0"
    let requests = Mutex(0)
    let connection = try Connection.exchange { request in
        requests.withLock { $0 += 1 }
        #expect(request.method == "GET")
        let body: String
        switch request.target {
        case "/mgmt/tm/sys/version":
            body = """
                {"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}
                """
        case "/mgmt/tm/cm/device":
            body = #"{"items":[{"selfDevice":true,"machineId":"lab"}]}"#
        case pools:
            body = """
                {"kind":"tm:ltm:pool:poolcollectionstate","totalItems":1,"items":[
                    {"name":"back","partition":"Common","fullPath":"/Common/back",
                     "generation":42,"description":"backend"}]}
                """
        case listeners:
            body = """
                {"kind":"tm:ltm:virtual:virtualcollectionstate","totalItems":2,"items":[
                    {"name":"front","partition":"Common","fullPath":"/Common/front",
                     "generation":7,"pool":"/Common/back","destination":"/Common/192.0.2.1%42:443"},
                    {"name":"pending","partition":"Common","fullPath":"/Common/pending",
                     "generation":9,"pool":"/Common/missing","destination":"/Common/192.0.2.1:443"}]}
                """
        default:
            Issue.record("Unexpected route: \(request.target)")
            return Response(status: 404, headers: [], body: [])
        }
        return Response(status: 200, headers: [Header("Content-Type", "application/json")], body: Array(body.utf8))
    }
    let driver = try RestDriver(connection)
    let pool = InventoryRequest(
        authority: "site", kind: "ltm/pool", partition: "Common",
        fields: ["description"], pageSize: 2, maxRows: 2)
    let virtual = InventoryRequest(
        authority: "site", kind: "ltm/virtual", partition: "Common",
        fields: ["default-pool", "destination"], pageSize: 3, maxRows: 3)
    let front = Key(kind: "ltm/virtual", name: "/Common/front")
    let pending = Key(kind: "ltm/virtual", name: "/Common/pending")
    let backend = Key(kind: "ltm/pool", name: "/Common/back")
    let scan: InventoryScan
    let allFields: InventoryScan
    let matching: InventoryScan
    let unqualified: InventoryScan
    do {
        let retained: View
        do {
            let captured = try await driver.inventorySnapshot([pool, virtual])
            #expect(captured.member == "machineId:lab" && captured.version == "21.1.0.1")
            #expect(captured.build == "0.0.26" && captured.readAt.timeIntervalSince1970 > 0)
            #expect(captured.view.count == 3 && captured.view.authority == "site")
            switch try captured.link(from: front, field: "default-pool") {
            case .resolved(let observation):
                #expect(observation.key == backend && observation == captured.view[backend])
                #expect(observation.revision == 42)
            default:
                Issue.record("The observed pool did not resolve")
            }
            guard case .notLoaded = try captured.link(from: pending, field: "default-pool"),
                  case .notLoaded = try captured.link(from: front, field: "rules")
            else {
                Issue.record("An unread link was treated as known")
                return
            }
            let beforeSearch = requests.withLock { $0 }
            scan = try await captured.search(InventorySearch(
                criteria: [.address("192.0.2.1")], kind: "ltm/virtual", partition: "Common", fields: []))
            matching = try await captured.search(InventorySearch(
                criteria: [.name("frnt", maxEdits: 1), .address("192.0.2.1", routeDomain: .exact(42)),
                           .equals(field: "destination", value: .endpoint("192.0.2.1%42:443"))],
                kind: "ltm/virtual", fields: ["destination"]))
            unqualified = try await captured.search(InventorySearch(
                criteria: [.address("192.0.2.1", routeDomain: .unqualified)]))
            do {
                _ = try await captured.search(InventorySearch(criteria: []))
                Issue.record("An empty search was accepted")
            } catch let error as BigipError {
                #expect(error.code == "bigip.inventory.search")
            }
            #expect(requests.withLock { $0 } == beforeSearch)
            allFields = try await captured.scan(InventoryQuery(kind: "ltm/virtual"))
            retained = captured.view
        }
        #expect(retained[backend]?.revision == 42)
        #expect(retained.refused.isEmpty)
    }
    let before = requests.withLock { $0 }
    #expect(scan.sharesRevision(with: allFields))
    #expect(!scan.hasCoverage)
    #expect(matching.sharesRevision(with: unqualified) && !matching.hasCoverage)
    let matchPage = try await matching.page(limit: 2)
    #expect(matchPage.rows.map(\.key) == [front] && matchPage.next == nil)
    #expect(try await unqualified.page(limit: 2).rows.map(\.key) == [pending])

    let cursor: InventoryCursor
    do {
        let first = try await scan.page(limit: 1)
        let listener = try #require(first.rows.first)
        #expect(first.rows.count == 1 && listener.key == front)
        #expect(listener.field("default-pool") == nil)
        cursor = try #require(first.next)
    }
    do {
        _ = try await allFields.page(limit: 1, after: cursor)
        Issue.record("A different scan accepted the cursor")
    } catch let error as BigipError {
        #expect(error.code == "bigip.inventory.continuation")
    }
    let cancelled = Task {
        withUnsafeCurrentTask { $0?.cancel() }
        return try await scan.page(limit: 1, after: cursor)
    }
    let ended = await cancelled.result
    #expect(throws: CancellationError.self) { try ended.get() }
    let second = try await scan.page(limit: 1, after: cursor)
    #expect(second.rows.map(\.key) == [pending] && second.next == nil)
    let full = try await allFields.page(limit: 2)
    #expect(full.rows.map(\.key) == [front, pending] && full.next == nil)
    #expect(full.rows.first?.field("default-pool")?.state == .known(.text("/Common/back")))
    #expect(requests.withLock { $0 } == before)

    do {
        _ = try await driver.inventorySnapshot([pool, pool])
        Issue.record("Duplicate pool observations were accepted")
    } catch let error as BigipError {
        #expect(error.code == "bigip.inventory.duplicate")
    }
}

@Test(.timeLimit(.minutes(1))) func aRestDriverRefreshesSelectedInventoryCollections() async throws {
    let path = "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
        + "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0"
    let state = Mutex((reads: 0, generation: 12, blockNext: false))
    let ready = AsyncStream<Void>.makeStream()
    let release = AsyncStream<Void>.makeStream()
    defer {
        ready.continuation.finish()
        release.continuation.finish()
    }

    let set = try await RestDriver(Connection.exchange { request in
        #expect(request.method == "GET")
        let body: String
        switch request.target {
        case "/mgmt/tm/sys/version":
            body = """
                {"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}
                """
        case "/mgmt/tm/cm/device":
            body = #"{"items":[{"selfDevice":true,"machineId":"lab"}]}"#
        case path:
            let (generation, blocked) = state.withLock { state in
                state.reads += 1
                let blockNext = state.blockNext
                state.blockNext = false
                return (state.generation, blockNext)
            }
            if blocked {
                ready.continuation.yield(())
                for await _ in release.stream {}
            }
            body = """
                {"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":1,"items":[
                    {"name":"probe","partition":"Common","fullPath":"/Common/probe",
                     "generation":\(generation),"interval":5}]}
                """
        default:
            Issue.record("Unexpected route: \(request.target)")
            return Response(status: 404, headers: [], body: [])
        }
        return Response(status: 200, headers: [Header("Content-Type", "application/json")], body: Array(body.utf8))
    }).inventorySet([InventoryRequest(
        authority: "site", kind: "ltm/monitor/http", partition: "Common",
        fields: ["interval"], pageSize: 2, maxRows: 2)])

    let scope = InventoryScope(kind: "ltm/monitor/http", partition: "Common")
    let query = InventoryQuery(kind: scope.kind, partition: scope.partition)
    let original = try await set.snapshot()
    let originalScan = try await original.scan(query)
    let projection = try set.projection(scope)
    #expect(original.member == "machineId:lab" && original.view.authority == "site")
    #expect(original.version == "21.1.0.1" && original.build == "0.0.26")
    #expect(original.readAt == projection.readAt && projection.observations.first?.revision == 12)

    try await set.refresh([])
    #expect(state.withLock { $0.reads } == 1)
    state.withLock {
        $0.generation = 13
        $0.blockNext = true
    }
    let pending = Task { try await set.refresh([scope]) }
    defer { pending.cancel() }
    var readyEvents = ready.stream.makeAsyncIterator()
    try #require(await readyEvents.next() != nil)
    pending.cancel()
    await #expect(throws: CancellationError.self) {
        try await pending.value
    }
    let cancelledScan = try await set.snapshot().scan(query)
    #expect(originalScan.sharesRevision(with: cancelledScan))
    release.continuation.finish()

    try await set.refresh([scope, scope])
    #expect(state.withLock { $0.reads } == 3)
    let newScan = try await set.snapshot().scan(query)
    #expect(!originalScan.sharesRevision(with: newScan))
    let earlier = try await originalScan.page(limit: 2)
    let newer = try await newScan.page(limit: 2)
    #expect(earlier.rows.first?.revision == 12)
    #expect(newer.rows.first?.revision == 13)
}

// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation
import Synchronization
import Testing

private let lookupTarget =
    "/mgmt/tm/sys/connection?options=cs-client-addr,2001:db8::80%257,cs-client-port,4321,ss-server-port,8443,all-properties"

private func lookupQuery() throws -> ConnectionLookup {
    let client = try #require(IPAddress("2001:db8::80"))
    return ConnectionLookup(endpoints: [.client: .socket(client, routeDomain: 7, port: 4321), .origin: .port(8443)], maxRows: 10)
}

private func lookupFixture(
    reads: Counter, lookups: Counter, originPort: UInt16 = 8443, pause: Duration = .zero
) throws -> RestDriver {
    try RestDriver(.exchange { request in
        reads.value.add(1, ordering: .relaxed)
        #expect(request.method == "GET")
        let body: String
        switch request.target {
        case "/mgmt/tm/sys/version":
            body = #"{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}"#
        case "/mgmt/tm/cm/device":
            body = #"{"items":[{"selfDevice":true,"machineId":"lab"}]}"#
        case lookupTarget:
            lookups.value.add(1, ordering: .relaxed)
            if pause > .zero { try await Task.sleep(for: pause) }
            body = #"""
                {"kind":"tm:sys:connection:connectionstats","selfLink":"https://localhost\#(lookupTarget)&ver=21.1.0.1",
                 "entries":{"row":{"nestedStats":{"entries":{
                     "csClientAddr":{"description":"2001:db8::80%7"},"csClientPort":{"value":4321},
                     "csServerAddr":{"description":"192.0.2.9"},"csServerPort":{"value":443},
                     "ssClientAddr":{"description":"192.0.2.10"},"ssClientPort":{"value":3210},
                     "ssServerAddr":{"description":"198.51.100.10"},"ssServerPort":{"value":\#(originPort)},
                     "csBytesIn":{"value":9007199254740993},"protocol":{"value":6},"slot":{"description":"1"}
                 }}}}}
                """#
        default:
            Issue.record("Unexpected route \(request.target)")
            return Response(status: 404)
        }
        return Response(status: 200, headers: [Header("X-F5-API-Status", "sampled")], body: Array(body.utf8))
    })
}

@Suite struct ConnectionLookupTests {
    @Test func readsBothLegsAndCopiesExactScope() async throws {
        let lookups = Counter()
        let driver = try lookupFixture(reads: Counter(), lookups: lookups)
        let query = try lookupQuery()
        let before = Date()
        let result = try await driver.lookupConnections(query)
        #expect(lookups.value.load(ordering: .relaxed) == 1)
        #expect(result.device.member == "machineId:lab")
        #expect(result.device.version == "21.1.0.1" && result.device.build == "0.0.26")
        let readStartedAt = try #require(result.readStartedAt)
        #expect(readStartedAt >= before && readStartedAt <= Date())
        #expect(result.query == query)
        #expect(result.warning == "sampled")
        #expect(result.connections.count == 1)
        let row = try #require(result.connections.first)
        #expect(row.client.ip == IPAddress("2001:db8::80") && row.client.routeDomain == 7)
        #expect(row.listener.ip == IPAddress("192.0.2.9") && row.listener.port == 443)
        #expect(row.translatedSource?.port == 3210 && row.origin?.port == 8443)
        #expect(row.clientLeg.bytesReceived == 9_007_199_254_740_993)
        #expect(row.originLeg.bytesReceived == nil && row.ipProtocol == 6 && row.slot == "1")
    }

    @Test func foreignRowsAreTypedIntegrityErrors() async throws {
        let lookups = Counter()
        let driver = try lookupFixture(reads: Counter(), lookups: lookups, originPort: 8444)
        do {
            _ = try await driver.lookupConnections(lookupQuery())
            Issue.record("The lookup accepted a foreign origin")
        } catch BigipError.integrity(let detail) {
            #expect(detail.code == "bigip.rest.reply" && detail.delivery == "answered")
        }
        #expect(lookups.value.load(ordering: .relaxed) == 1)
    }

    @Test func invalidScopeAndCancelledTaskDoNotRead() async throws {
        let reads = Counter()
        let driver = try lookupFixture(reads: reads, lookups: Counter())
        await #expect(throws: BigipError.self) {
            try await driver.lookupConnections(.init(endpoints: [:], maxRows: 10))
        }
        #expect(await code {
            _ = try await driver.lookupConnections(.init(endpoints: [.origin: .port(0)], maxRows: 10))
        } == "bigip.c.argument")
        let query = try lookupQuery()
        await #expect(throws: CancellationError.self) {
            try await Task {
                withUnsafeCurrentTask { $0?.cancel() }
                return try await driver.lookupConnections(query)
            }.value
        }
        #expect(reads.value.load(ordering: .relaxed) == 0)
    }

    @Test func cancellationEndsAnInFlightLookup() async throws {
        let lookups = Counter()
        let driver = try lookupFixture(reads: Counter(), lookups: lookups, pause: .seconds(1))
        let query = try lookupQuery()
        await #expect(throws: CancellationError.self) {
            try await withLimit(.zero, after: {
                while lookups.value.load(ordering: .relaxed) == 0 {
                    try await Task.sleep(for: .milliseconds(5))
                }
            }) {
                try await driver.lookupConnections(query)
            }
        }
        #expect(lookups.value.load(ordering: .relaxed) == 1)
    }
}

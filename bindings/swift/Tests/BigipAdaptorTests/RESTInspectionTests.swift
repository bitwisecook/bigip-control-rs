// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation
import Synchronization
import Testing

@Test func restInspectionPreservesHeadErrorStatusAndRepeatedHeaders() async throws {
    let calls = Mutex(0)
    let driver = try RestDriver(.exchange { request in
        switch request.target {
        case "/mgmt/tm/sys/version":
            #expect(request.method == "GET")
            let version = #"{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}"#
            return Response(status: 200, body: Array(version.utf8))
        case "/mgmt/tm/cm/device":
            #expect(request.method == "GET")
            let member = #"{"items":[{"selfDevice":true,"machineId":"lab"}]}"#
            return Response(status: 200, body: Array(member.utf8))
        default:
            break
        }
        calls.withLock { $0 += 1 }
        #expect(request.method == "HEAD")
        #expect(request.target == "/mgmt/tm/ltm/pool?tag=one&tag=two&empty=")
        #expect(request.body.isEmpty)
        return Response(status: 403, headers: [Header("x-fixture", "first"), Header("x-fixture", "second")])
    })
    let response = try await driver.inspect(
        .head, route: "/mgmt/tm/ltm/pool", query: [
            URLQueryItem(name: "tag", value: "one"),
            URLQueryItem(name: "tag", value: "two"),
            URLQueryItem(name: "empty", value: nil),
        ])
    #expect(response.status == 403)
    #expect(response.body.isEmpty)
    #expect(response.headers.map(\.name) == ["x-fixture", "x-fixture"])
    #expect(response.headers.map(\.valueBytes) == [Data("first".utf8), Data("second".utf8)])
    #expect(calls.withLock { $0 } == 1)
}

@Test func restInspectionRefusesNulAndPreCancelledReadsBeforeExchange() async throws {
    let driver = try RestDriver(.exchange { _ in
        Issue.record("An invalid or cancelled request reached the exchange")
        return Response(status: 500)
    })
    await #expect(throws: BigipError.self) {
        try await driver.inspect(
            .get, route: "/mgmt/tm/ltm/pool/{resource-id}", parameters: ["/Common/bad\0name"])
    }
    await #expect(throws: CancellationError.self) {
        try await Task {
            withUnsafeCurrentTask { $0?.cancel() }
            return try await driver.inspect(.get, route: "/mgmt/tm/ltm/pool")
        }.value
    }
}

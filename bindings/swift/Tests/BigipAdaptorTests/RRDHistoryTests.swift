// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation
import Synchronization
import Testing

private let utility = "/mgmt/tm/util/bash"
private let memory = RRDQuery(dataset: .memory,
                              start: Date(timeIntervalSince1970: 1_700_000_000),
                              end: Date(timeIntervalSince1970: 1_700_000_110),
                              resolutionSeconds: 30)

private func rrdReply(_ request: Request, member: String = "lab") -> Response {
    let body: String
    switch request.target {
    case "/mgmt/tm/sys/version":
        body = #"""
            {"entries":{"version":{"nestedStats":{"entries":{
                "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}
            """#
    case "/mgmt/tm/cm/device":
        body = #"{"items":[{"selfDevice":true,"machineId":"\#(member)"}]}"#
    case utility:
        #expect(request.method == "POST")
        #expect(String(decoding: request.body, as: UTF8.self).contains(
            "rrdtool fetch /var/rrd/memory AVERAGE --resolution 30 --start 1700000000 --end 1700000110"))
        body = #"{"kind":"tm:util:bash:runstate","commandResult":"Rtmmused Rtmmmemory\n1700000040: NaN 0\n1700000100: 25.25 90\n\n__bigip_shell_status=0\n"}"#
    default:
        Issue.record("Unexpected route: \(request.target)")
        return Response(status: 404, headers: [], body: [])
    }
    return Response(status: 200, headers: [Header("Content-Type", "application/json")], body: Array(body.utf8))
}

@Test func swiftRRDHistoryOwnsTheVerifiedRows() async throws {
    let result: RRDSample
    do {
        let connection = try Connection.exchange(verifiesTLS: true) { rrdReply($0) }
        result = try await RestDriver(connection).rrdHistory(memory)
    }
    #expect(result.member == "machineId:lab")
    #expect(result.device.version == "21.1.0.1" && result.device.build == "0.0.26")
    #expect(result.query.start == memory.start && result.query.end == memory.end)
    #expect(result.query.resolutionSeconds == 30 && result.readStartedAt.timeIntervalSince1970 > 0)
    #expect(result.columns == ["Rtmmmemory", "Rtmmused"] && result.observedStepSeconds == 60)
    #expect(result.rows.map(\.time) == [Date(timeIntervalSince1970: 1_700_000_040),
                                       Date(timeIntervalSince1970: 1_700_000_100)])
    #expect(result.rows.map(\.values) == [[0, nil], [90, 25.25]])
}

@Test func swiftRRDHistoryRefusesAChangedMember() async throws {
    let reads = Mutex(0)
    let connection = try Connection.exchange(verifiesTLS: true) { request in
        let member = reads.withLock { count in
            if request.target == utility { count += 1 }
            return count == 0 ? "lab" : "other"
        }
        return rrdReply(request, member: member)
    }
    do {
        _ = try await RestDriver(connection).rrdHistory(memory)
        Issue.record("RRD history accepted a changed member")
    } catch let error as BigipError {
        #expect(error.detail.code == "bigip.device.identity-changed")
    }
    #expect(reads.withLock { $0 } == 1)
}

@Test func swiftRRDHistoryRefusesInvalidOrCancelledRequests() async throws {
    let connection = try Connection.exchange(verifiesTLS: true) { _ in
        Issue.record("RRD history sent a request")
        return Response(status: 404, headers: [], body: [])
    }
    let driver = try RestDriver(connection)
    let fractional = RRDQuery(dataset: .memory, start: memory.start.addingTimeInterval(0.5),
                              end: memory.end, resolutionSeconds: 30)
    await #expect(throws: BigipError.self) { _ = try await driver.rrdHistory(fractional) }
    let task = Task {
        withUnsafeCurrentTask { $0?.cancel() }
        return try await driver.rrdHistory(memory)
    }
    await #expect(throws: CancellationError.self) { _ = try await task.value }
}

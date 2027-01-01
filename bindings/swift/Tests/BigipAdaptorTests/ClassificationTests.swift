// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipTransport
import Testing

@Suite struct ClassificationTests {
    @Test func copiesObservedMarkersFromFullAndProjectedRecords() async throws {
        let kind = "security/log/profile"
        let path = "/mgmt/tm/security/log/profile"
        let connection = try Connection.exchange { request in
            #expect(request.method == "GET")
            let route = request.target.split(separator: "?").first.map(String.init)
            let body: String
            switch route {
            case "/mgmt/tm/sys/version":
                body = """
                    {"entries":{"version":{"nestedStats":{"entries":{
                        "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}
                    """
            case "/mgmt/tm/cm/device":
                body = #"{"items":[{"selfDevice":true,"machineId":"lab"}]}"#
            case path:
                body = """
                    {"kind":"tm:security:log:profile:profilecollectionstate","totalItems":3,"items":[
                        {"name":"system","partition":"Common","fullPath":"/Common/system",
                         "generation":12,"builtIn":"enabled"},
                        {"name":"unread","partition":"Common","fullPath":"/Common/unread"},
                        {"name":"user","partition":"Common","fullPath":"/Common/user",
                         "generation":14,"builtIn":"disabled"}
                    ]}
                    """
            default:
                Issue.record("Unexpected route: \(request.target)")
                return Response(status: 404, headers: [], body: [])
            }
            return Response(status: 200, headers: [Header("Content-Type", "application/json")], body: Array(body.utf8))
        }
        let driver = try RestDriver(connection)
        let full: [Observation]
        do {
            let adaptor = try await Adaptor.open(["east-a": driver])
            let view = try await adaptor.device("east-a").load(kinds: [kind], whole: true)
            full = view.observations
        }
        let projected: [Observation]
        do {
            let capture = try await driver.inventorySnapshot([
                InventoryRequest(authority: "east-a", kind: kind, partition: "Common",
                                 fields: ["built-in"], pageSize: 4, maxRows: 4),
            ])
            let scan = try await capture.scan(InventoryQuery(kind: kind, partition: "Common", fields: []))
            projected = try await scan.page(limit: 4).rows
        }
        #expect(projected.allSatisfy { $0.fields.isEmpty })
        #expect(full.map(\.classification) == projected.map(\.classification))
        let byName = Dictionary(uniqueKeysWithValues: projected.map { ($0.key.name, $0.classification) })
        guard case .system(let system) = try #require(byName["/Common/system"]),
              case .user(let user) = try #require(byName["/Common/user"])
        else {
            Issue.record("Explicit security log profile markers did not produce classifications")
            return
        }
        #expect(system.field == "built-in" && system.source == "rest" && system.revision == 12)
        #expect(user.field == "built-in" && user.source == "rest" && user.revision == 14)
        #expect(byName["/Common/unread"] == .unknown)
    }
}

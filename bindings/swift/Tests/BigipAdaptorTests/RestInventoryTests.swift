// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipTransport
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

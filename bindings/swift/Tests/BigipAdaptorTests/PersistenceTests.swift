// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipTransport
import Foundation
import Testing

@Suite struct PersistenceTests {
    @Test(arguments: [false, true])
    func scopedCountUsesTheProtectedDriver(incomplete: Bool) async throws {
        let read = Counter()
        let https = try Connection.exchange(verifiesTLS: true) { request in
            #expect(request.method == "POST")
            #expect(request.target == "/mgmt/tm/util/bash")
            let command = String(decoding: request.body, as: UTF8.self)
            let output: String
            if command.contains("show sys version") {
                output = "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n"
            } else if command.contains("list /cm device recursive self-device base-mac") {
                output = "cm device /Common/a {\n self-device true\n base-mac 02:00:00:00:00:01\n}\n"
            } else {
                #expect(command.contains("show ltm persistence persist-records pool /Tenant/App/web node-addr 2001:db8::1%0 node-port 8443"))
                read.value.add(1, ordering: .relaxed)
                output = "Sys::Persistent Connections\nTotal records returned: \(incomplete ? 1 : 0)\n"
            }
            let body = try JSONEncoder().encode([
                "kind": "tm:util:bash:runstate", "commandResult": output + "\n__bigip_shell_status=0\n"
            ])
            return Response(status: 200, headers: [Header("Content-Type", "application/json")], body: Array(body))
        }
        let driver = try TmshDriver(.shellOverRest(https))
        let adaptor = try await Adaptor.open(["east-a": driver])
        let device = try adaptor.device("east-a")
        let ip = try #require(IPAddress("2001:db8::1"))
        let query = PersistenceQuery.poolMember(pool: "/Tenant/App/web", address: ip, routeDomain: 0, port: 8443)
        if incomplete {
            #expect(await code { _ = try await device.persistenceCount(query) } == "bigip.persistence.reply")
        } else {
            let start = Date()
            let evidence = try await device.persistenceCount(query)
            #expect(evidence.query == query)
            #expect(evidence.records == 0)
            #expect(evidence.device.member == "baseMac:02:00:00:00:00:01")
            #expect(evidence.device.version == "21.1.0.4")
            #expect(evidence.device.build == "0.0.3")
            #expect(evidence.readStartedAt >= start && evidence.readStartedAt <= Date())
        }
        #expect(read.value.load(ordering: .relaxed) == 1)
        let invalid = PersistenceQuery.poolMember(pool: "/Tenant/App/web", address: ip, port: 0)
        #expect(await code { _ = try await device.persistenceCount(invalid) } == "bigip.swift.argument")
        #expect(read.value.load(ordering: .relaxed) == 1)
    }
}

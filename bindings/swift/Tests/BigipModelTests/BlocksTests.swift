// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold nested blocks.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipModel
import BigipTransport
import Foundation
import Testing

private let saved = URL(filePath: #filePath).appending(path: "../../../../../fixtures/blocks.scf")
    .standardizedFileURL.path

private func loaded() async throws -> View {
    let driver = try ArchiveDriver(.file(saved), format: .scf)
    let device = try await Adaptor.open(["backup": driver]).device("backup")
    return try await device.load(
        Ltm.ProfileHttp.self, Net.DnsResolver.self, Net.TunnelsTunnel.self, Apm.PolicyPolicyItem.self)
}

@Suite struct BlocksTests {
    @Test func oneBlockHasTypedFieldsAndLinks() async throws {
        let view = try await loaded()
        // The file leaves out the block, so each of its fields is unknown.
        let plain = try #require(try view.object(Ltm.ProfileHttp.self, named: "/Common/plain").explicitProxy)
        #expect(#expect(throws: BigipError.self) { try plain.enabled }?.code == "bigip.view.not-provided")
        let profile = try view.object(Ltm.ProfileHttp.self, named: "/Common/proxy")
        let proxy = try #require(try profile.explicitProxy)
        #expect(try proxy.enabled == true)
        #expect(try proxy.hostNames == ["proxy.example.com", "proxy.example.net"])
        let users = try #require(try proxy.tunnelName).usedBy
        #expect(users.map(\.field) == ["explicit-proxy.tunnel-name"])
        #expect(users.first?.owner is Ltm.ProfileHttp)
    }

    @Test func blocksWithNamesAreFoundAtEachDepth() async throws {
        let zones = try await loaded().object(Net.DnsResolver.self, named: "/Common/names").forwardZones
        #expect(zones.map(\.name) == ["example.com", "example.net"])
        let servers = try #require(zones["example.com"]).nameservers
        #expect(servers.map(\.name) == ["192.0.2.53:53", "192.0.2.54:53"])
    }

    @Test func blocksWithoutNamesKeepTheirOrder() async throws {
        let rules = try await loaded().object(Apm.PolicyPolicyItem.self, named: "/Common/start").rules
        #expect(try rules.map { try $0.caption } == ["Successful", "fallback"])
        #expect(try rules.map { try $0.nextItem?.name } == ["/Common/allow", "/Common/deny"])
    }
}

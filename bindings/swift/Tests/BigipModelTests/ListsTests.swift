// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold a list, and words that the catalogue does not have.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipModel
import BigipTransport
import Foundation
import Testing

private let saved = URL(filePath: #filePath).appending(path: "../../../../../fixtures/lists.scf")
    .standardizedFileURL.path

private func backup() async throws -> Device {
    let driver = try ArchiveDriver(.file(saved), format: .scf)
    return try await Adaptor.open(["backup": driver]).device("backup")
}

@Suite struct ListsTests {
    @Test(arguments: [("two-words", ["session", "basket"]), ("one-word", ["session"]), ("no-word", [])])
    func anEmptyListIsNotAFieldThatIsNotSet(name: String, words: [String]) async throws {
        let view = try await backup().load(Ltm.ProfileHttp.self)
        #expect(try view.object(Ltm.ProfileHttp.self, named: "/Common/\(name)").encryptCookies == words)
    }

    @Test func anItemHasItsTypeOrStaysText() async throws {
        let device = try await backup()
        let modes = try await device.load(Ltm.ProfileHttp2.self).all(Ltm.ProfileHttp2.self).first?.activationModes
        #expect(modes == [.alpn, .unrecognised("h3")])
        typealias Session = Ltm.MessageRoutingDiameterProfileSession
        #expect(try await device.load(Session.self).all(Session.self).first?.arrayAcctApplicationId == [3, 4])
        let allow = try await device.load(Sys.Sshd.self).object(Sys.Sshd.self).allow
        let network = try #require(IPNetwork("10.0.0.0/8"))
        #expect(allow == [.value(network), "192.0.2.5", .text("ALL")])
    }

    @Test func aMonitorHasTheAddressAndThePortOfItsProbes() async throws {
        let view = try await backup().load(Ltm.MonitorTcp.self, Ltm.MonitorIcmp.self, Ltm.MonitorHttps.self)
        #expect(try view.object(Ltm.MonitorTcp.self, named: "/Common/own-port").destination == ProbeTarget(port: 8080))
        let six = try #require(try view.object(Ltm.MonitorHttps.self, named: "/Common/six").destination)
        #expect(six.port == 443 && six.description == "2001:db8::5.443")
        let one = try view.object(Ltm.MonitorIcmp.self, named: "/Common/one-host").destination
        #expect(one == ProbeTarget(host: Address("192.0.2.5")))
        for text in ["*:*", "*:80", "*", "192.0.2.5%2:*", "2001:db8::5.*", "2001:db8::5"] {
            #expect(ProbeTarget(text)?.description == text)
        }
        for text in ["", "web", "*:http", "192.0.2.5:70000"] { #expect(ProbeTarget(text) == nil) }
    }

    @Test func anOpenSetTakesANewWord() async throws {
        let tx = try await backup().transaction()
        try tx.edit(Ltm.ProfileHttp2.named("/Common/modes")) { $0.activationModes = [.npn, .unrecognised("h3")] }
        #expect(throws: BigipError.self) {
            try tx.edit(Ltm.Pool.named("/Common/web")) { $0.serviceDownAction = .unrecognised("explode") }
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The links between the objects of a view, over fixtures/tls-path/backup.ucs.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipModel
import BigipTransport
import Foundation
import Testing

private let archive = URL(filePath: #filePath).appending(path: "../../../../../fixtures/tls-path/backup.ucs")
    .standardizedFileURL.path

private func backup() async throws -> Device {
    let driver = try ArchiveDriver(.file(archive), format: .ucs)
    return try await Adaptor.open(["backup": driver]).device("backup")
}

private func shop() async throws -> View {
    try await backup().load(
        Ltm.Virtual.self, follow: ["profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"])
}

private func pairs(_ server: Ltm.Virtual) throws -> [(Sys.FileSslCert, Sys.FileSslKey)] {
    try server.profiles.objects(Ltm.ProfileClientSsl.self).flatMap { profile in
        try profile.certKeyChain.map { (try #require(try $0.cert), try #require(try $0.key)) }
    }
}

@Suite struct LinksTests {
    @Test(arguments: [("/Shop/checkout", "4A0FC301", true), ("/Shop/mismatch", "9B21", false)])
    func aVirtualServerLeadsToItsCertificateAndKey(name: String, serial: String, match: Bool) async throws {
        let found = try pairs(try await shop().object(Ltm.Virtual.self, named: name))
        #expect(found.count == 1)
        let (certificate, key) = try #require(found.first)
        #expect(try certificate.serialNumber == serial)
        #expect(try certificate.matches(key) == match)
        #expect(try #require(try certificate.notAfter) > Date.now)
    }

    @Test func aKeyWithAPassphraseIsAnError() async throws {
        let (certificate, key) = try #require(
            try pairs(try await shop().object(Ltm.Virtual.self, named: "/Shop/locked")).first)
        #expect(code { _ = try certificate.matches(key) } == "bigip.view.not-readable")
    }

    @Test func aCertificateKnowsItsUsers() async throws {
        let (certificate, _) = try #require(
            try pairs(try await shop().object(Ltm.Virtual.self, named: "/Shop/checkout")).first)
        let users = try certificate.usedBy
        #expect(!users.isEmpty)
        #expect(users.allSatisfy { $0.field == "cert" && $0.owner is Ltm.ProfileClientSsl })
    }

    @Test func aPartKnowsItsObject() async throws {
        let view = try await shop()
        let server = try view.object(Ltm.Virtual.self, named: "/Shop/checkout")
        #expect(try view.all(Ltm.Virtual.self).count == 3 && view.all(Ltm.Virtual.self).contains(server))
        #expect(server.parent == nil)
        let profile = try #require(try server.profiles.objects(Ltm.ProfileClientSsl.self).first)
        for entry in try profile.certKeyChain {
            #expect(entry.parent as? Ltm.ProfileClientSsl == profile)
            #expect(try view.object(entry.ref) as? Ltm.ProfileClientSslCertKeyChain == entry)
        }
        #expect(try server.profilesEntries.count == server.profiles.count)
    }

    @Test func aMissingObjectIsNotFound() async throws {
        let view = try await shop()
        #expect(code { _ = try view.object(Ltm.Virtual.self, named: "/Shop/nothing") } == "bigip.view.not-found")
        #expect(try view.find(Ltm.Virtual.self, named: "/Shop/nothing") == nil)
        #expect(try view.all(Ltm.Pool.self).isEmpty)
        #expect(code { _ = try view.all(Ltm.PoolMember.self) } == "bigip.view.part")
    }

    @Test func aFieldThatIsNotSetIsNil() async throws {
        let server = try await shop().object(Ltm.Virtual.self, named: "/Shop/checkout")
        #expect(try server.description == nil && server.defaultPool == nil && server.defaultPoolLink == nil)
        #expect(try server.destination?.port == 443)
    }

    @Test func aLinkShowsWhyItLeadsNowhere() async throws {
        let view = try await backup().load(Ltm.Virtual.self)
        let profiles = try view.object(Ltm.Virtual.self, named: "/Shop/checkout").profiles
        let link = try #require(profiles.first)
        #expect(!link.isLoaded && link.name.hasPrefix("/") && link.error?.code == "bigip.view.not-loaded")
        #expect(link.description.hasSuffix("(not-loaded)"))
        #expect(code { _ = try profiles.objects() } == "bigip.view.not-loaded")
    }

    @Test func anArchiveHasNoAccountAndNoIdentity() async throws {
        let device = try await backup()
        #expect(try await device.access() == nil)
        await #expect(throws: BigipError.self) { try await device.identity() }
    }

    @Test func valuesHaveTheSyntaxOfTheDevice() throws {
        for text in [
            "10.0.0.1:443", "/Common/10.0.0.1%5:443", "2001:db8::1.443", "::.0", "::1", "1::",
            "2001:db8:0:1:0:0:0:1%2.80", "/Common/web.example.test:443",
        ] {
            let endpoint = try #require(Endpoint(text))
            #expect(Endpoint(endpoint.description) == endpoint)
        }
        #expect(Endpoint("2001:db8:0:0:0:0:0:1.443")?.description == "2001:db8::1.443")
        for text in ["10.0.0.1", "10.0.0.1%5", "2001:db8::1", "::", "::1%7", "1:0:2:3:4:5:6:7", "1:0:0:2::"] {
            #expect(Address(text)?.description == text)
        }
        #expect(Address("any%5")?.description == "0.0.0.0%5" && Address("any6")?.description == "::")
        #expect(Address("10.0.0.1:80") == nil)
        let inside = try #require(IPAddress("10.200.0.1"))
        #expect(try #require(IPNetwork("10.1.2.3%5/8")).contains(inside))
        #expect(try !#require(IPNetwork("10.0.0.0/9")).contains(inside))
        #expect(try !#require(IPNetwork("::/0")).contains(inside))
        for text in ["10.0.0.1", "10.0.0.1/32", "10.1.2.3%5/8", "::1%2", "any", "any6%2", "::/0"] {
            #expect(IPNetwork(text)?.description == text)
        }
        #expect(IPNetwork("10.0.0.1") != IPNetwork("10.0.0.1/32"))
        #expect(IPNetwork("any")?.prefix == 0 && IPNetwork("::1")?.prefix == 128 && IPNetwork("10.0.0.0/33") == nil)
    }
}

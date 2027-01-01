// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The typed documents of the engines.

import BigipAdaptor
import BigipDocument
import BigipDriver
import BigipErrors
import BigipModel
import BigipTransport
import Foundation
import Testing

private let fixtures = URL(filePath: #filePath).appending(path: "../../../../../fixtures").standardizedFileURL

private func fixture(_ name: String) throws -> String {
    try String(contentsOf: fixtures.appending(path: "documents/\(name)"), encoding: .utf8)
}

private func service(_ document: Document<As3.Adc>) throws -> As3.ServiceHttps {
    try #require(document.all(As3.ServiceHttps.self).first)
}

@Suite struct DocumentsTests {
    @Test func aServiceLeadsToItsCertificateAndKey() throws {
        let as3 = try As3.parse(fixture("as3.json"), as: As3.Adc.self)
        #expect(as3.findings.filter(\.isError).isEmpty)
        let tls = try #require(try service(as3).serverTLS?.block as? As3.TlsServer)
        let entry = try #require(try tls.certificates.first)
        let certificate = try #require(try entry.certificate.block)
        #expect(try certificate.privateKey == .text("fixture-hush-key"))
        #expect(certificate.node.usedBy.map(\.path) == ["/shop/web/tls/certificates/0/certificate"])
        #expect(certificate.node.usedBy.first?.object == entry)
    }

    @Test func aLinkGivesTheObjectAndItsPlace() throws {
        let as3 = try As3.parse(fixture("as3.json"), as: As3.Adc.self)
        let tenant = try #require(try as3.root.objects.of(As3.Tenant.self)["shop"])
        let web = try #require(try tenant.objects.of(As3.Application.self)["web"])
        let pool = try #require(try service(as3).pool?.block)
        #expect(try web.objects.of(As3.Pool.self)["pool"] == pool)
        #expect(as3["/shop/web/pool"] == pool)
        #expect(as3["/shop/web/none"] == nil)
        let monitors = try #require(try pool.monitors)
        #expect(monitors.first?.block == nil)
        let health = try #require(monitors.last?.block)
        #expect(health.node.parent == web)
        #expect([health.node.name, health.node.path] == ["health", "/shop/web/health"])
        #expect(as3.all(As3.Monitor.self) == [health])
    }

    @Test func eachValueHasItsType() throws {
        let as3 = try As3.parse(fixture("as3.json"), as: As3.Adc.self)
        let service = try service(as3)
        #expect(try service.virtualPort == .integer(443))
        let pool = try #require(try service.pool?.block)
        #expect(try pool.loadBalancingMode == .leastConnectionsMember)
        #expect(try pool.minimumMembersActive == 1)
        #expect(try pool.label == nil)
        #expect(pool.node.isGiven("loadBalancingMode"))
        #expect(!pool.node.isGiven("minimumMembersActive"))
        let time = try #require(try as3.root.controls?.archiveTimestamp)
        #expect(time == ISO8601DateFormatter().date(from: "2026-12-24T18:30:00Z"))
    }

    @Test func aLinkToTheDeviceFindsItsObjectInAView() async throws {
        let as3 = try As3.parse(fixture("as3.json"), as: As3.Adc.self)
        let link = try #require(try service(as3).profileHTTP.device)
        #expect(link.path == "/Common/http" && link.kinds == ["ltm/profile/http"])
        let saved = fixtures.appending(path: "checkout.scf").path
        let device = try await Adaptor.open(["east-a": ArchiveDriver(.file(saved), format: .scf)]).device("east-a")
        let view = try await device.load(Ltm.Pool.self)
        let pool = try #require(try view.all(Ltm.Pool.self).first)
        #expect(try DeviceLink(pool.name, kinds: ["ltm/pool"]).find(in: view) as? Ltm.Pool == pool)
        #expect(throws: BigipError.self) { try DeviceLink("/Common/none", kinds: ["ltm/pool"]).find(in: view) }
        #expect(throws: BigipError.self) { try link.find(in: view) }
    }

    @Test func parseTakesTheClassOfOneBlock() throws {
        let monitor = #"{"class": "Monitor", "monitorType": "http"}"#
        #expect(type(of: try As3.parse(monitor, as: As3.MonitorHttp.self).root) == As3.MonitorHttp.self)
        #expect(try As3.parse(monitor, as: As3.Monitor.self).root is As3.MonitorHttp)
        #expect(throws: BigipError.self) { try As3.parse(monitor, as: As3.MonitorTcp.self) }
        #expect(throws: BigipError.self) { try As3.parse(monitor, as: Onboarding.Vlan.self) }
    }

    @Test func aBlockGivesItsNativeObject() throws {
        let whole = try Onboarding.parse(fixture("do.json"))
        let own = try #require(whole.all(Onboarding.SelfIp.self).first)
        let native = try own.object
        #expect(native.name == "/Common/internal-self")
        #expect(try native.vlan != nil)
        let block = try Onboarding.parse(fixture("do.json"), as: Onboarding.Device.self)
        let part = try #require(block.all(Onboarding.Vlan.self).first)
        #expect(throws: BigipError.self) { try part.object }
    }

    @Test func aFaultIsAnErrorAtTheRead() throws {
        let document = try Onboarding.parse(fixture("do-faults.json"))
        #expect(document.findings.filter(\.isError).count == 2)
        let wrong = try #require(document["/Common/wrong-type"] as? Onboarding.Vlan)
        #expect(#expect(throws: BigipError.self) { try wrong.tag }?.code == "bigip.document.type")
        let lost = try #require(document["/Common/no-vlan"] as? Onboarding.SelfIp)
        #expect(#expect(throws: BigipError.self) { try lost.vlan }?.code == "bigip.document.missing")
        #expect(document["/Common/later-class"] is UnknownBlock)
    }

    @Test func noTextForAPersonShowsASecret() throws {
        for name in ["do.json", "do-faults.json"] {
            let document = try Onboarding.parse(fixture(name))
            let blocks = document.all(Block.self).map { "\($0) \($0.node)" }
            let shown = ["\(document)"] + document.findings.map { "\($0)" } + blocks
            #expect(!shown.joined().contains("hush"))
        }
        let fault = #expect(throws: BigipError.self) { try As3.parse(#"{"passphrase": "hush"#) }
        #expect(!"\(String(describing: fault))".contains("hush"))
    }

    @Test func theResourcesOfTheDeclarativeApiAreNativeObjects() throws {
        let resources = try DeclarativeApi.parse(fixture("declared.json")).root.resources
        #expect(resources.count == 3)
        let server = try #require(try resources[0].object as? Ltm.Virtual)
        #expect(try server.defaultPool?.name == resources[2].object.name)
        #expect(throws: BigipError.self) { try resources[1].object }
    }

    @Test func eachEngineBuildsItsClasses() throws {
        let fast = try Fast.parse(#"{"name": "mine/other", "parameters": {"size": 5}}"#)
        #expect(fast.findings.filter(\.isError).isEmpty)
        let iapp = try Iapps.parse(#"{"name": "shop", "template": "/Common/f5.http"}"#).root as? Iapps.Service
        #expect(try iapp?.template.device?.kinds == ["sys/application/template"])
        #expect(try IappsLx.parse(#"{"name": "shop"}"#).root.node.path.isEmpty)
    }
}

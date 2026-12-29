// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipApplication
import BigipDriver
import BigipErrors
import BigipEstate
import BigipTransport
import Foundation
import Testing

private func fixture(_ name: String) -> URL {
    URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("fixtures/estate")
        .appendingPathComponent(name)
}

private func manifest() throws -> [UInt8] {
    let source = try Data(contentsOf: fixture("checkout-rehearsal.json"))
    let fixture = try #require(JSONSerialization.jsonObject(with: source) as? [String: Any])
    let manifest = try #require(fixture["manifest"])
    return Array(try JSONSerialization.data(withJSONObject: manifest))
}

private actor RefusingExchange: Exchange {
    private(set) var methods: [String] = []

    func send(_ request: Request) async throws -> Response {
        methods.append(request.method)
        return Response(
            status: 403, headers: [Header("Content-Type", "application/json")],
            body: Array(#"{"code":403,"message":"fixture refused"}"#.utf8))
    }
}

@Suite struct EstateTests {
    @Test func aReleasePlanCopiesItsStagesAndDependencyOrder() throws {
        let input = try Data(contentsOf: fixture("checkout-two-site-release.json"))
        let plan = try ReleasePlan(document: Array(input))
        #expect(plan.application == "checkout")
        #expect(plan.blueRevision == "blue-v1" && plan.greenRevision == "green-v2")
        #expect(plan.stages.map(\.number) == [1, 2])
        #expect(plan.stages.map(\.promotion) == [false, true])
        let first = try #require(plan.stages.first)
        let east = try #require(first.allocations.first)
        #expect(first.allocations.count == 1 && east.site == "east")
        #expect(east.ingress.name == "/Common/checkout")
        #expect(east.before.map(\.basisPoints) == [10_000, 0])
        #expect(east.after.map(\.basisPoints) == [9_500, 500])
        let activation = try #require(first.steps.first { $0.activation && $0.object == east.ingress })
        #expect(activation.requires.map(\.name) == ["/Common/checkout-backend", "/Common/checkout-green"])

        let promotion = try #require(plan.stages.last)
        #expect(promotion.allocations.map(\.site) == ["east", "west"])
        #expect(promotion.allocations.allSatisfy { $0.after.map(\.basisPoints) == [0, 10_000] })
    }

    @Test func anInvalidReleaseDocumentIsRefusedOffline() throws {
        do throws(BigipError) {
            _ = try ReleasePlan(document: Array("{}".utf8))
            Issue.record("The empty release document was accepted")
        } catch {
            #expect(error.code == "bigip.swift.release-plan")
            #expect(error.detail.delivery == "not-sent")
            #expect(error.detail.message.contains("missing field"))
        }
    }

    @Test func anEstatePreviewKeepsBlockedStepsAndFailedReadDetails() async throws {
        let archive = try ArchiveDriver(
            .file(fixture("checkout.scf").path), format: .scf)
        let estate = Estate(manifest: try manifest())
        let result = try await estate.preview(drivers: ["east": archive])
        #expect(result.steps.map(\.action) == [
            .alreadySatisfied, .alreadySatisfied, .alreadySatisfied, .blocked, .blocked, .blocked,
        ])
        #expect(result.steps.map(\.object.name) == [
            "/Common/checkout-tcp", "/Common/checkout-backend", "/Common/checkout",
            "/Common/checkout-east", "/Common/checkout-a", "/Common/checkout.example.net",
        ])
        let listener = try #require(result.steps.first { $0.object.name == "/Common/checkout" })
        #expect(listener.requires.contains { $0.authority == "east" && $0.name == "/Common/checkout-backend" })
        #expect(result.steps.filter { $0.action == .blocked }.allSatisfy { $0.reason != nil })
        #expect(result.diagnostics.map(\.object) == result.steps.filter { $0.action == .blocked }.map(\.object))
        #expect(result.diagnostics.allSatisfy {
            $0.classification == "unsupported" && $0.delivery == "not-sent"
                && $0.message == "no driver for this authority"
        })

        do {
            _ = try await estate.preview(drivers: ["unrelated": archive])
            Issue.record("A driver outside the manifest was accepted")
        } catch let error as BigipError {
            #expect(error.detail.message.contains("unknown authority unrelated"))
        }
    }

    @Test func aConnectedRefusalReportsDeliveryAndSendsOnlyReads() async throws {
        let wire = RefusingExchange()
        let rest = try RestDriver(.exchange(wire))
        let estate = Estate(manifest: try manifest())
        let result = try await estate.preview(drivers: ["east": rest])
        let methods = await wire.methods
        #expect(!methods.isEmpty && methods.allSatisfy { $0 == "GET" })
        #expect(result.steps.allSatisfy { $0.action == .blocked })
        #expect(result.diagnostics.contains {
            $0.object.authority == "east" && $0.classification == "denied" && $0.delivery == "answered"
        })
    }
}

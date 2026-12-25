// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation
import Testing

@Suite struct As3Tests {
    static let folder = URL(fileURLWithPath: #filePath).appendingPathComponent("../../../../../fixtures/as3-deployment")
        .standardized

    static func read(_ name: String) throws -> String {
        try String(contentsOf: folder.appendingPathComponent(name), encoding: .utf8)
    }

    /// Answers from the lines of replies.tsv: the method, the path, the status and the body.
    static func device() async throws -> Device {
        var replies: [String: Response] = [:]
        for line in try read("replies.tsv").split(separator: "\n") {
            let part = line.split(separator: "\t", maxSplits: 3).map(String.init)
            replies["\(part[0]) \(part[1])"] = Response(
                status: try #require(UInt16(part[2])), headers: [Header("Content-Type", "application/json")],
                body: Array(part[3].utf8))
        }
        let connection = try Connection.exchange { [replies] request in
            let path = request.target.split(separator: "?")[0]
            return replies["\(request.method) \(path)"] ?? Response(status: 404, headers: [], body: [])
        }
        return try await Adaptor.open(["east-a": try RestDriver(connection)]).device("east-a")
    }

    func showsTheObjects(_ change: Transaction, _ operation: String) async throws {
        #expect(try change.tenantReviews().isEmpty)
        try await change.compare()
        let reviews = try change.tenantReviews()
        let review = try #require(reviews.first)
        #expect(reviews.count == 1 && review.tenant == "Shop" && review.version == "3.56.0-10")
        #expect(review.lockKey == nil && review.drift.isEmpty && review.changes.count == 1)
        let made = try #require(review.changes.first)
        #expect(made.effect == .create && made.key == Key(kind: "ltm/pool", name: "/Shop/A1/web"))
        #expect(made.properties.isEmpty && !made.onlySecrets)
        do {
            _ = try await change.qualify()
            Issue.record("no refusal")
        } catch let error as BigipError {
            #expect(error.detail.code == "bigip.qualify.capability" && error.detail.message.contains(operation))
        }
    }

    @Test func aComparisonShowsTheObjects() async throws {
        let device = try await Self.device()
        let tenant = try device.as3Workload(try Self.read("declaration.json"), tenant: "Shop", owner: "payments")
        try await showsTheObjects(tenant, "deploy@3.56.0-10")
        let application = try await device.fastRender(try Self.read("render.json"))
        #expect(application.template == "own/pool" && application.tenant == "Shop" && application.name == "A1")
        #expect(application.declaration.contains("\"web\""))
        try await showsTheObjects(
            try device.fastWorkload(application, owner: "payments"), "deploy-application@3.56.0-10")
    }

    @Test func aWrongInputIsRefused() async throws {
        let device = try await Self.device()
        #expect { try device.as3Workload(#"{"a": hidden}"#, tenant: "Shop", owner: "payments") } throws: { error in
            let detail = (error as? BigipError)?.detail
            return detail?.code == "bigip.c.argument" && detail?.message.contains("hidden") == false
        }
        #expect(throws: BigipError.self) { try device.as3Retirement("Common", owner: "payments") }
        #expect(throws: BigipError.self) {
            try device.fastRetirement(tenant: "Shop", application: "a/b", owner: "payments")
        }
        #expect(try device.as3Retirement("Shop", owner: "payments", requestID: "retire").requestID == "retire")
    }

    @Test func anUnknownWordKeepsItsText() {
        let word = TemporaryFile.Reason("later")
        #expect(word == .unrecognised("later") && word.text == "later" && !word.isKnown)
        #expect(TemporaryFile.Reason("no-access") == .noAccess)
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipEstate
import BigipTransport
import Foundation
import Testing

private actor DroppedSwitchReply: Exchange {
    enum LostReply: Error { case switchReply }

    let device: FixtureDevice
    private var dropNextSwitch = false

    init(_ device: FixtureDevice) { self.device = device }
    func arm() { dropNextSwitch = true }

    func send(_ request: Request) async throws -> Response {
        let reply = try device.answer(request)
        if dropNextSwitch && request.method == "PATCH" && request.target.hasPrefix("/mgmt/tm/transaction/") {
            dropNextSwitch = false
            throw LostReply.switchReply
        }
        return reply
    }
}

/// The two-participant pool fixture mirrors `bindings/c/tests/adaptor/adaptor_test.c`.
private struct Rehearsal {
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    let pool = "/P/checkout"
    let first = "/P/web1:8443"
    let second = "/P/web2:8443"
    let authorities = ["east-a", "east-b"]
    let eastA: FixtureDevice
    let eastB: FixtureDevice
    let exchange: DroppedSwitchReply

    init() throws {
        let members = [(first, 2 as Int64), (second, 1 as Int64)]
        eastA = try FixtureDevice.pool(pool, members: members)
        eastB = try FixtureDevice.pool(pool, members: members)
        exchange = DroppedSwitchReply(eastA)
    }

    func adaptor() async throws -> Adaptor {
        try await Adaptor.open(drivers: [
            "east-a": try RestDriver(.exchange(exchange)),
            "east-b": try RestDriver(.fixture(eastB)),
        ], providers: .journal(folder.path))
    }

    func draft(_ adaptor: Adaptor, estate: CheckedEstate, name: String, ratio: Int64) throws -> EstateStage {
        let stage = try estate.stage(release: "checkout", name: name, authorities: authorities, onFailure: .hold)
        for authority in authorities {
            let device = try adaptor.device(authority)
            let key = try device.key(kind: "ltm/pool", path: pool)
            let transaction = try device.transaction()
            try transaction.set(key, ["members", first, "ratio"], to: .integer(ratio))
            try stage.use(transaction)
        }
        return stage
    }

    func removeJournal() { try? FileManager.default.removeItem(at: folder) }
}

@Suite struct CheckedEstateTests {
    @Test func aPreparedStageCanStopBeforeTheDecision() async throws {
        let fixture = try Rehearsal()
        defer { fixture.removeJournal() }
        let adaptor = try await fixture.adaptor()
        let estate = try CheckedEstate(adaptor: adaptor)
        let draft = try fixture.draft(adaptor, estate: estate, name: "stop", ratio: 8)
        let id = draft.id
        let preview = try await draft.preview()
        #expect(fixture.authorities.allSatisfy { preview.contains($0) })
        let prepared = try await draft.prepare()
        #expect(prepared.id == id)
        let status = try await estate.status(id)
        #expect(status.state == "prepared" && !status.decided)
        #expect(status.participants.map(\.name) == fixture.authorities)
        let stopped = try await prepared.stop()
        #expect(stopped.id == id && stopped.state == "aborted" && !stopped.decided)
        #expect(try await estate.status(id) == stopped)
        #expect(fixture.eastA.ratio(pool: fixture.pool, member: fixture.first) == 2)
        #expect(fixture.eastB.ratio(pool: fixture.pool, member: fixture.first) == 2)
    }

    @Test func aCompleteSwitchReturnsOrderedParticipantRuns() async throws {
        let fixture = try Rehearsal()
        defer { fixture.removeJournal() }
        let adaptor = try await fixture.adaptor()
        let estate = try CheckedEstate(adaptor: adaptor)
        let draft = try fixture.draft(adaptor, estate: estate, name: "commit", ratio: 6)
        let prepared = try await draft.prepare()
        let results = try await prepared.commit()
        #expect(results.map(\.name) == fixture.authorities)
        #expect(results.allSatisfy { $0.committed && !$0.run.isEmpty && $0.attempt != nil })
        let status = try await estate.status(draft.id)
        #expect(status.state == "committed" && status.decided)
        #expect(fixture.eastA.ratio(pool: fixture.pool, member: fixture.first) == 6)
        #expect(fixture.eastB.ratio(pool: fixture.pool, member: fixture.first) == 6)
    }

    @Test func recoveryReopensTheJournalAndDoesNotRepeatTheFirstSwitch() async throws {
        let fixture = try Rehearsal()
        defer { fixture.removeJournal() }
        let id = try await leaveUncertainStage(fixture)
        let earlier = fixture.eastA.commits
        #expect(fixture.eastA.ratio(pool: fixture.pool, member: fixture.first) == 6)
        #expect(fixture.eastB.ratio(pool: fixture.pool, member: fixture.first) == 2)

        let reopened = try await fixture.adaptor()
        let estate = try CheckedEstate(adaptor: reopened)
        let before = try await estate.status(id)
        #expect(before.state == "decided" && before.decided)
        let recovered = try await estate.recover()
        let after = try #require(recovered.first { $0.id == id })
        #expect(after.state == "committed" && after.decided)
        #expect(try await estate.status(id) == after)
        #expect(fixture.eastA.commits == earlier)
        #expect(fixture.eastB.ratio(pool: fixture.pool, member: fixture.first) == 6)
    }

    private func leaveUncertainStage(_ fixture: Rehearsal) async throws -> String {
        let adaptor = try await fixture.adaptor()
        let estate = try CheckedEstate(adaptor: adaptor)
        let draft = try fixture.draft(adaptor, estate: estate, name: "lost-switch", ratio: 6)
        let prepared = try await draft.prepare()
        await fixture.exchange.arm()
        do {
            _ = try await prepared.commit()
            Issue.record("The lost switch reply did not interrupt commit")
        } catch let error as BigipError {
            #expect(error.detail.kind == "in-doubt")
            #expect(error.detail.inDoubt)
        }
        return draft.id
    }
}

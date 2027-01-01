// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The front door in Swift: an adaptor, a device, a load, and a transaction with its run and
// outcome, over the fixture device. It mirrors bindings/c/tests/adaptor/adaptor_test.c.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipSecret
import BigipTransport
import Foundation
import Synchronization
import Testing

let pool = "/P/checkout"
let web1 = "/P/web1:8443"
let web2 = "/P/web2:8443"

func fixture() throws -> FixtureDevice {
    try FixtureDevice.pool(pool, members: [(web1, 2), (web2, 1)])
}

func openFixture(_ device: FixtureDevice) async throws -> Adaptor {
    try await Adaptor.open(["east-a": try RestDriver(.fixture(device))])
}

func code(of body: () async throws -> Void) async -> String? {
    do {
        try await body()
        return nil
    } catch let error as BigipError {
        return error.code
    } catch {
        return "\(type(of: error))"
    }
}

struct PrivateResolverError: Error, CustomStringConvertible {
    let description = "private resolver message"
}

/// An exchange written in Swift: it gives each request to the fixture, and can wait before a
/// write or a read.
struct ForwardingExchange: Exchange {
    let device: FixtureDevice
    var pause: Duration = .zero
    var pauseReads: Duration = .zero
    var verifiesTLS = false
    let calls = Counter()
    let writes = Counter()

    /// Waits until a write is on its way, which is after the admission.
    func waitForWrite() async throws {
        while writes.value.load(ordering: .relaxed) == 0 { try await Task.sleep(for: .milliseconds(5)) }
    }

    func send(_ request: Request) async throws -> Response {
        calls.value.add(1, ordering: .relaxed)
        if request.method != "GET" { writes.value.add(1, ordering: .relaxed) }
        let wait = request.method == "GET" ? pauseReads : pause
        if wait > .zero {
            try await Task.sleep(for: wait)
        }
        return try device.answer(request)
    }
}

/// Waits for the body, and cancels it when the limit passes first. The limit starts after `ready`.
func withLimit<T: Sendable>(
    _ limit: Duration, after ready: @escaping @Sendable () async throws -> Void = {},
    _ body: @escaping @Sendable () async throws -> T
) async throws -> T {
    let waiting = Task { try await body() }
    let timer = Task {
        try await ready()
        try await Task.sleep(for: limit)
        waiting.cancel()
    }
    defer { timer.cancel() }
    return try await waiting.value
}

/// Waits until the transaction has a run.
func admitted(_ tx: Transaction) async throws -> Run {
    for _ in 0..<200 {
        if let run = tx.run { return run }
        try await Task.sleep(for: .milliseconds(5))
    }
    return try #require(tx.run)
}

final class Counter: Sendable {
    let value = Atomic<Int>(0)
}

@Suite struct AdaptorTests {
    @Test func statisticsJoinTmctlRowsToTheLoadedView() async throws {
        let shellCalls = Counter()
        let connection = try Connection.exchange { request in
            let body: String
            switch request.target {
            case "/mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true":
                #expect(request.method == "GET")
                body = #"{"fullPath":"/P/service","generation":9}"#
            case "/mgmt/tm/auth/user/stat-reader":
                #expect(request.method == "GET")
                body = #"{"partitionAccess":[{"name":"all-partitions","role":"admin"}]}"#
            case "/mgmt/tm/util/bash":
                #expect(request.method == "POST")
                shellCalls.value.add(1, ordering: .relaxed)
                body = #"{"kind":"tm:util:bash:runstate","commandResult":"name,clientside.pkts_in,clientside.pkts_out\n/P/service,9007199254740993,bad\n/P/unseen,1,2\n__bigip_shell_status=0\n"}"#
            default:
                Issue.record("Unexpected route \(request.target)")
                return Response(status: 404)
            }
            return Response(status: 200, headers: [Header("Content-Type", "application/json")], body: Array(body.utf8))
        }.withAccount("stat-reader")
        let rest = try RestDriver(connection)
        let tmctl = try TmctlDriver(.shellOverRest(connection))
        let adaptor = try await Adaptor.open(["east-a": [tmctl, rest] as [Driver], "east-b": rest])
        let device = try adaptor.device("east-a")
        let other = try adaptor.device("east-b")
        let kind = "ltm/virtual"
        let view = try await device.load(keys: [try device.key(kind: kind, path: "/P/service")])

        #expect(await code { _ = try await other.statistics(view, kind: kind) } == "bigip.key.invalid")
        #expect(shellCalls.value.load(ordering: .relaxed) == 0)

        let facet = try await device.statistics(view, kind: kind)
        let sample = try #require(facet.samples.first)
        #expect(facet.authority == "east-a" && facet.samples.count == 1)
        #expect(sample.object.kind == kind && sample.object.name == "/P/service" && sample.object.parent == nil)
        #expect(sample.source == "tmctl")
        #expect(sample.values["\(kind)#clientside.pkts-in"] == .integer(9_007_199_254_740_993))
        #expect(sample.timeUnixNanoseconds == nil && sample.epoch == nil)
        #expect(facet.unjoined.count == 1 && facet.refused.first?.text == "bad")
        #expect(shellCalls.value.load(ordering: .relaxed) == 1)
    }

    @Test func aLoadGivesATypedView() async throws {
        let lab = try fixture()
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")
        #expect(device.authority == "east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        #expect(key.kind == "ltm/pool" && key.name == pool)

        let view = try await device.load(keys: [key])
        #expect(view.count == 1)
        let observed = try #require(view[key])
        #expect(observed.presence == .present)
        #expect(observed.source == "rest")
        let mode = try #require(observed.field("load-balancing-mode"))
        guard case .known(.text) = mode.state else {
            Issue.record("load-balancing-mode is \(mode.state)")
            return
        }
        #expect(observed.parts.count == 2)
        #expect(observed.parts[0].observation.field("ratio")?.value == .integer(2))
        let members = try #require(observed.field("members")?.value?.list)
        #expect(members.count == 2 && members[0].text == web1)

        await #expect(throws: BigipError.self) { try await device.load() }
        #expect(await code { _ = try await device.load() } == "bigip.c.argument")
        do {
            _ = try device.key(kind: "ltm/no-such-kind", path: "/P/x")
            Issue.record("an unknown kind made a key")
        } catch .invalid(let detail) {
            #expect(detail.errorClass == "invalid")
        } catch {
            Issue.record("an unknown kind gave \(error)")
        }
    }

    @Test func aNamedEntryIsAddedOrDeleted() async throws {
        let lab = try fixture()
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let web3 = key.part(kind: "ltm/pool/members", name: "/P/web3:8443")
        #expect(web3.parent == key && key.parent == nil)
        let other = try device.key(kind: "ltm/pool", path: "/P/other")
        #expect(web3 != other.part(kind: web3.kind, name: web3.name))

        // The key of a part from a view names the same member.
        let view = try await device.load(keys: [key])
        let member = try #require(view[key]?.part(web1)).key
        #expect(member == key.part(kind: "ltm/pool/members", name: web1))
        let tx = try device.transaction(requestID: "members-1")
        try tx.edit {
            Edit.add(web3, ["ratio": 5])
            Edit.delete(member)
        }
        try await tx.load()
        let preview = try tx.preview()
        #expect(preview.isReady && preview.changes.map(\.key) == [web3, member])
        #expect(try await tx.commit().committed)
        #expect(lab.ratio(pool: pool, member: web3.name) == 5 && lab.ratio(pool: pool, member: web2) == 1)
    }

    @Test func aNativeWorkloadDraftDoesNotAdmitARun() async throws {
        let lab = try fixture()
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")
        let transaction = try device.workload(
            """
            version: 1
            application: shop
            owner: payments
            components:
              web: {kind: ltm/pool, role: east, name: /P/web}
            """, placement: ["east": "east-a"], requestID: "workload-draft")
        #expect(transaction.requestID == "workload-draft")
        #expect(transaction.run == nil)
        #expect(lab.ratio(pool: pool, member: web1) == 2)
    }

    @Test func iAppAndIAppsLXCreationReturnUnadmittedDrafts() async throws {
        let lab = try fixture()
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")
        let input = SecretToken("inputs", version: "v1")
        let classic = try device.iappCreation(
            "/P/shop", template: "/P/web", generation: 5, parameters: input,
            owner: "payments", requestID: "classic-draft")
        let lx = try device.iappsLXCreation(
            "shop", templateID: "91f50c46-cbc2-45cc-a086-e9ef9383eb3e", generation: 6,
            inputs: input, owner: "payments", requestID: "lx-draft")
        #expect(classic.requestID == "classic-draft" && classic.run == nil)
        #expect(lx.requestID == "lx-draft" && lx.run == nil)
    }

    @Test func onboardingRefusesAnInvalidTaskAndRedactsAnInvalidDocument() async throws {
        let lab = try fixture()
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")
        #expect(await code { _ = try await device.onboardingTask("../info") } == "bigip.key.invalid")
        do {
            _ = try await device.onboardingPreview(#"{"password": fixture-marker}"#)
            Issue.record("The malformed DO document was accepted")
        } catch let error as BigipError {
            #expect(error.code == "bigip.c.argument")
            #expect(!error.detail.message.contains("fixture-marker"))
        }
        #expect(lab.ratio(pool: pool, member: web1) == 2)
    }

    @Test func anAS3DraftIsLocalAndComparisonNeedsAnAS3Route() async throws {
        let driver = ForwardingExchange(device: try fixture(), verifiesTLS: true)
        let adaptor = try await Adaptor.open(["east-a": try RestDriver(.exchange(driver))])
        let device = try adaptor.device("east-a")
        let declaration = """
            {"class":"ADC","schemaVersion":"3.50.0","Shop":{"class":"Tenant",
             "Web":{"class":"Application","template":"generic"}}}
            """
        let before = driver.calls.value.load(ordering: .relaxed)
        let draft = try device.as3Workload(declaration, tenant: "Shop", owner: "payments", requestID: "shop-as3")
        #expect(draft.requestID == "shop-as3")
        #expect(draft.run == nil)
        #expect(!(try draft.preview()).isReady)
        #expect(await code {
            _ = try device.as3Workload(declaration, tenant: "Other", owner: "payments")
        } == "bigip.preview.path")
        #expect(driver.calls.value.load(ordering: .relaxed) == before)

        await #expect(throws: BigipError.self) { try await draft.compare() }
        #expect(draft.run == nil)
        #expect(driver.writes.value.load(ordering: .relaxed) == 0)
    }

    @Test func aTransactionCommitsAndReverts() async throws {
        let lab = try fixture()
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let draft = try device.declaredWorkload(
            """
            {"partition":"P","name":"shop","resources":[
              {"kind":"tm:ltm:pool","properties":{"name":"web"}}
            ]}
            """, owner: "payments", requestID: "shop")
        #expect(draft.requestID == "shop")
        let tx = try device.transaction(requestID: "change-1")
        #expect(tx.requestID == "change-1")
        try tx.edit {
            Edit.set(key, ["members", web1, "ratio"], 5)
        }

        let unread = try tx.preview()
        #expect(!unread.isReady && unread.blockers.isEmpty)
        #expect(unread.json.contains("\"requirements\":[\"ltm pool \(pool)\"]"))

        try await tx.load()
        let preview = try tx.preview()
        #expect(preview.isReady && preview.changes.count == 1)
        let change = preview.changes[0]
        #expect(change.classification == "managed_change")
        #expect(change.key == key)
        #expect(change.path == ["members", web1, "ratio"])
        #expect(change.before == .integer(2) && change.value == .integer(5))
        #expect(change.operation == "set")
        #expect(preview.digest.count == 64)
        #expect(try tx.check().isEmpty)

        #expect(tx.run == nil)
        let outcome = try await tx.commit()
        #expect(outcome.committed && outcome.attempt != nil)
        #expect(lab.ratio(pool: pool, member: web1) == 5 && lab.ratio(pool: pool, member: web2) == 1)

        let run = try #require(tx.run)
        #expect(outcome.run?.id == run.id)
        let found = try await adaptor.run(run.id)
        let status = try await found.status()
        #expect(status.state == "committed" && status.id == run.id)

        let reverted = try await outcome.revert()
        #expect(reverted.committed && lab.ratio(pool: pool, member: web1) == 2)
    }

    @Test func editsConvergePendingAndAStoredPreview() async throws {
        let lab = try fixture()
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)

        let later = try device.transaction()
        try later.converge(key, ["description": .pending("the cloud address")])
        try await later.load()
        do {
            _ = try await later.qualify()
            Issue.record("qualify accepted a pending value")
        } catch let error as BigipError {
            #expect(error.code == "bigip.preview.pending")
        }

        let planned = try device.transaction(requestID: "plan-1")
        try planned.set(key, ["members", web1, "ratio"], to: 7)
        try await planned.load()
        let stored = try planned.stored()
        #expect(stored.contains("\"digest\""))

        let other = try await openFixture(lab)
        let again = try other.device("east-a")
        let restored = try again.restore(stored)
        let outcome = try await restored.commit()
        #expect(outcome.committed && lab.ratio(pool: pool, member: web1) == 7)
        #expect(throws: BigipError.self) { _ = try again.restore("{\"version\":0}") }
    }

    @Test func anExchangeInSwiftCarriesASecret() async throws {
        let lab = try fixture().verified()
        #expect(lab.addMonitor("/P/probe", interval: 5))
        let driver = ForwardingExchange(device: lab, verifiesTLS: true)
        let lookups = Counter()
        let providers = Providers.inMemory.secrets { lookup in
            lookups.value.add(1, ordering: .relaxed)
            try await Task.sleep(for: .milliseconds(1))
            return lookup.location == "probe-v1" ? "dummy-one" : nil
        }
        let adaptor = try await Adaptor.open(["east-a": try RestDriver(.exchange(driver))], providers: providers)
        let device = try adaptor.device("east-a")
        let probe = try device.key(kind: "ltm/monitor/http", path: "/P/probe")

        let tx = try device.transaction()
        try tx.secret(probe, ["password"], SecretToken("probe-v1"))
        try await tx.load()
        let preview = try tx.preview()
        #expect(!preview.json.contains("dummy"))
        // No record gives the secret that it replaces, so the step has no inverse: the preview
        // says so, and the commit needs an accept.
        #expect(preview.irreversible.count == 1)
        let step = try #require(preview.irreversible.first)
        #expect(step.code == "bigip.preview.irreversible")
        #expect(step.detail.message.contains("password") && step.detail.record.contains("/P/probe"))
        #expect(await code { _ = try await tx.commit() } == "bigip.qualify.irreversible")
        #expect(!lab.hasPassword(monitor: "/P/probe"))
        #expect(lookups.value.load(ordering: .relaxed) == 0)
        try tx.acceptIrreversible()
        try tx.forbidIrreversible()
        #expect(await code { _ = try await tx.commit() } == "bigip.call.irreversible")

        let accepted = try device.transaction()
        try accepted.secret(probe, ["password"], SecretToken("probe-v1"))
        try accepted.acceptIrreversible()
        let outcome = try await accepted.commit()
        #expect(outcome.committed && lab.hasPassword(monitor: "/P/probe"))
        #expect(driver.calls.value.load(ordering: .relaxed) > 0)
        #expect(lookups.value.load(ordering: .relaxed) > 0)

        // The revert has no earlier value to write, so an accept does not let it go.
        outcome.acceptIrreversible()
        outcome.forbidIrreversible()
        do {
            _ = try await outcome.revert()
            Issue.record("a revert of a secret succeeded")
        } catch let error as BigipError {
            #expect(error.code == "bigip.revert.irreversible")
        }
    }

    @Test func anExchangeErrorIsNoAnswer() async throws {
        struct Broken: Error {}
        let adaptor = try await Adaptor.open(["east-a": try RestDriver(.exchange { _ in throw Broken() })])
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        do {
            _ = try await device.load(keys: [key])
            Issue.record("a load without an answer succeeded")
        } catch BigipError.unavailable(let detail) {
            #expect(detail.code == "bigip.driver.failed")
        }
    }

    @Test func aCancelledTaskEndsTheWaitAndNotTheRun() async throws {
        let lab = try fixture()
        let driver = ForwardingExchange(device: lab, pause: .milliseconds(300))
        let adaptor = try await Adaptor.open(["east-a": try RestDriver(.exchange(driver))])
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let tx = try device.transaction(requestID: "late")
        try tx.set(key, ["members", web1, "ratio"], to: 6)

        let waiting = Task { try await tx.commit() }
        let run = try await admitted(tx)
        waiting.cancel()
        let started = ContinuousClock.now
        switch await waiting.result {
        case .success:
            Issue.record("the cancelled wait gave an outcome")
        case .failure(let error):
            #expect(error is CancellationError)
        }
        #expect(ContinuousClock.now - started < .milliseconds(250))

        let outcome = try await run.outcome()
        #expect(outcome.committed && lab.ratio(pool: pool, member: web1) == 6)
        #expect(lab.commits == 1)
    }

    @Test func aCancelFromAnotherTaskEndsAHeldWaitAndNotTheRun() async throws {
        let lab = try fixture()
        let driver = ForwardingExchange(device: lab, pause: .seconds(1))
        let adaptor = try await Adaptor.open(["east-a": try RestDriver(.exchange(driver))])
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let tx = try device.transaction(requestID: "cancelled")
        try tx.set(key, ["members", web1, "ratio"], to: 8)

        let waiting = Task { try await tx.commit() }
        let canceller = Task.detached {
            try await driver.waitForWrite()
            waiting.cancel()
        }
        let result = await waiting.result
        try await canceller.value
        #expect(throws: CancellationError.self) { try result.get() }
        #expect(lab.writes == 0)

        let run = try await admitted(tx)
        let outcome = try await run.outcome()
        #expect(outcome.committed && lab.ratio(pool: pool, member: web1) == 8)
        #expect(lab.commits == 1)
    }

    @Test func aLimitEndsTheWaitAndNotTheRun() async throws {
        let lab = try fixture()
        let driver = ForwardingExchange(device: lab, pause: .seconds(1))
        let adaptor = try await Adaptor.open(["east-a": try RestDriver(.exchange(driver))])
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let tx = try device.transaction(requestID: "limited")
        try tx.set(key, ["members", web1, "ratio"], to: 6)

        await #expect(throws: CancellationError.self) {
            _ = try await withLimit(.milliseconds(50), after: driver.waitForWrite) { try await tx.commit() }
        }
        #expect(lab.writes == 0)

        let run = try await admitted(tx)
        let outcome = try await run.outcome()
        #expect(outcome.committed && lab.ratio(pool: pool, member: web1) == 6)
        #expect(lab.commits == 1)
    }

    @Test func aCancelBeforeTheAdmissionEndsTheRequest() async throws {
        let lab = try fixture()
        let driver = ForwardingExchange(device: lab, pauseReads: .milliseconds(200))
        let adaptor = try await Adaptor.open(["east-a": try RestDriver(.exchange(driver))])
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let tx = try device.transaction(requestID: "unread")
        try tx.set(key, ["members", web1, "ratio"], to: 4)

        await #expect(throws: CancellationError.self) {
            _ = try await withLimit(.milliseconds(50)) { try await tx.commit() }
        }
        // The read in progress ends; the work then stops before the admission.
        try await Task.sleep(for: .milliseconds(400))
        #expect(tx.run == nil)
        #expect(lab.writes == 0 && lab.commits == 0)
        #expect(lab.ratio(pool: pool, member: web1) == 2)
    }

    @Test func aCancelledTaskBeforeTheCallSendsNothing() async throws {
        let lab = try fixture()
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let tx = try device.transaction()
        try tx.set(key, ["members", web1, "ratio"], to: 9)
        let waiting = Task {
            withUnsafeCurrentTask { $0?.cancel() }
            return try await tx.commit()
        }
        let result = await waiting.result
        #expect(throws: CancellationError.self) { try result.get() }
        #expect(tx.run == nil && lab.writes == 0 && lab.commits == 0)
    }

    /// A transaction with a change of a policy item and of a pool. The item has an apply cycle,
    /// so the change makes a switch.
    func switchTransaction(_ device: Device, caption: String, ratio: Int64) throws -> Transaction {
        let key = try device.key(kind: "ltm/pool", path: pool)
        let item = try device.key(kind: "apm/policy/policy-item", path: "/P/portal_ent")
        let tx = try device.transaction()
        try tx.edit {
            Edit.set(item, ["caption"], .text(caption))
            Edit.set(key, ["members", web1, "ratio"], .integer(ratio))
        }
        return tx
    }

    @Test func aPreparedTransactionSwitchesOnCommitOrStops() async throws {
        let lab = try fixture()
        #expect(lab.addPortal("/P/portal"))
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")

        let tx = try switchTransaction(device, caption: "Begin", ratio: 7)
        try tx.setHoldLimit(.seconds(120))
        let prepared = try await tx.prepare()
        #expect(prepared.preview.isReady)
        #expect(try await prepared.run.status().state == "prepared")
        #expect(lab.ratio(pool: pool, member: web1) == 2 && lab.locks == 6)
        #expect(try await prepared.commit().committed)
        #expect(lab.ratio(pool: pool, member: web1) == 7 && lab.locks == 0)
        // Commit uses the handle up.
        do {
            _ = try await prepared.stop()
            Issue.record("a second stop of a prepared transaction did not fail")
        } catch BigipError.conflict(let detail) {
            #expect(detail.code == "bigip.prepare.done")
        }

        // A stop gives up the locks and leaves traffic alone.
        let second = try switchTransaction(device, caption: "Again", ratio: 3)
        let held = try await second.prepare()
        let stopped = try await held.stop()
        #expect(stopped.state == "stopped" && stopped.cause != nil)
        #expect(lab.ratio(pool: pool, member: web1) == 7 && lab.locks == 0)
    }

    @Test func theInputsOfAnIappGiveAWarning() async throws {
        // A device with no iApp service and no AS3, and a folder for the service.
        let connection = try Connection.exchange { request in
            Response(
                status: request.target.contains("/application/service/") || request.target.contains("~appsvcs")
                    ? 404 : 200,
                headers: [Header("Content-Type", "application/json")], body: Array(#"{"fullPath":"/P"}"#.utf8))
        }
        let adaptor = try await Adaptor.open(["east-a": try RestDriver(connection)])
        let device = try adaptor.device("east-a")
        let service = try device.key(kind: "sys/application/service", path: "/P/shop.app/shop")
        let tx = try device.transaction()
        try tx.set(service, ["review"], to: .text(#"{"path":"/P/web","generation":5}"#))
        try tx.secret(service, ["parameters"], SecretToken("inputs", version: "v1"))
        try await tx.load()
        let preview = try tx.preview()
        #expect(preview.blockers.isEmpty && preview.warnings.count == 1)
        let warning = try #require(preview.warnings.first)
        #expect(warning.detail.message.contains("a double quote or a backslash"))
        #expect(warning.detail.record.contains("/P/shop.app/shop"))
    }

    @Test func anOwnerThatTrafficUsesChangesByCopyOrInPlace() async throws {
        let lab = try fixture()
        #expect(lab.addPortal("/P/portal"))
        #expect(lab.serve("/P/vs", profile: "/P/portal"))
        let adaptor = try await openFixture(lab)
        let device = try adaptor.device("east-a")
        let item = try device.key(kind: "apm/policy/policy-item", path: "/P/portal_ent")
        let profile = try device.key(kind: "apm/profile/access", path: "/P/portal")

        let tx = try device.transaction()
        try tx.set(item, ["caption"], to: .text("Begin"))
        do {
            try tx.activation(profile, "maybe")
            Issue.record("an activation of no mode was accepted")
        } catch .invalid(let detail) {
            #expect(detail.message.contains("maybe"))
        } catch {
            Issue.record("\(error)")
        }
        try tx.activation(profile, "in-place")
        try await tx.load()
        let preview = try tx.preview()
        #expect(preview.isReady)
        #expect(preview.inPlace.count == 1)
        let owner = try #require(preview.inPlace.first)
        #expect(owner.code == "bigip.activation.in-place")
        #expect(owner.detail.message.contains("before the switch"))
        #expect(try await tx.commit().committed)
        // In place: the virtual server keeps the profile, with no copy.
        #expect(lab.virtualProfiles("/P/vs") == 2)
        #expect(try await device.presentCopy(of: profile) == nil)

        // An edit of an original can follow its copy.
        let first = try device.transaction()
        try first.activation(profile, "copy")
        try first.set(item, ["caption"], to: .text("First"))
        try await first.load()
        #expect(try await first.commit().committed)
        let copy = try #require(try await device.presentCopy(of: profile))
        #expect(copy.key.name.hasPrefix("/P/portal_g") && !copy.version.isEmpty)
        let second = try device.transaction()
        try second.followCopies()
        try second.set(item, ["caption"], to: .text("Second"))
        try await second.load()
        #expect(try second.preview().isReady)

        // A kind without a choice of activation is a blocker.
        let other = try device.transaction()
        try other.activation(try device.key(kind: "ltm/pool", path: pool), "copy")
        try await other.load()
        let blocked = try other.preview()
        #expect(!blocked.isReady)
        #expect(blocked.blockers.map(\.code) == ["bigip.activation.kind"])
    }

    @Test func aListOfDriversReadsAndWritesThroughItsFirstDriver() async throws {
        let lab = try fixture()
        let driver = ForwardingExchange(device: lab)
        let adaptor = try await Adaptor.open([
            "east-a": [try TmshDriver(.fixture(lab)), try RestDriver(.exchange(driver))],
            "east-b": try RestDriver(.fixture(lab)),
        ])
        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)

        // tmsh answers first and gives each field that it reads.
        let view = try await device.load(keys: [key])
        let observed = try #require(view[key])
        #expect(observed.source == "tmsh")
        let name = try #require(observed.fields.first?.name)
        #expect(observed.sourceOf(name) == "tmsh")
        #expect(observed.sources.isEmpty)
        for difference in view.differences {
            #expect(difference.source == "tmsh" && !difference.others.isEmpty)
            #expect(view[difference.key]?.differences[difference.field] == difference.others)
        }

        // tmsh carries the whole change, so it is one switch, not groups.
        let tx = try device.transaction(requestID: "ordered-1")
        try tx.set(key, ["members", web1, "ratio"], to: 5)
        try await tx.load()
        #expect(try tx.preview().groups.isEmpty)
        try tx.acceptOrdered()
        let outcome = try await tx.commit()
        #expect(outcome.committed && lab.ratio(pool: pool, member: web1) == 5)
        // REST only read the version and the base MAC, to prove that both reach one device.
        #expect(driver.calls.value.load(ordering: .relaxed) == 2)
        outcome.acceptOrdered()
    }

    @Test func aComposedCacheOnlyAnswersExplicitKeptLoads() async throws {
        let lab = try fixture()
        let exchange = ForwardingExchange(device: lab)
        let adaptor: Adaptor
        do {
            let rest = try RestDriver(.exchange(exchange))
            let list = try ListDriver([rest])
            let cache = try CachedDriver(list, maxAgeMilliseconds: 300_000)
            adaptor = try await Adaptor.open(drivers: ["east-a": cache])
        }

        let device = try adaptor.device("east-a")
        let key = try device.key(kind: "ltm/pool", path: pool)
        let first = try await device.loadKept(keys: [key], maxAgeMilliseconds: 300_000)
        #expect(first[key]?.part(web1)?.field("ratio")?.value == .integer(2))
        let requests = exchange.calls.value.load(ordering: .relaxed)
        #expect(requests > 0)

        let kept = try await device.loadKept(keys: [key], maxAgeMilliseconds: 300_000)
        #expect(kept[key]?.part(web1)?.field("ratio")?.value == .integer(2))
        #expect(exchange.calls.value.load(ordering: .relaxed) == requests)

        _ = try await device.load(keys: [key])
        let fresh = exchange.calls.value.load(ordering: .relaxed)
        #expect(fresh > requests)
        _ = try await device.loadKept(keys: [key], maxAgeMilliseconds: 0)
        #expect(exchange.calls.value.load(ordering: .relaxed) > fresh)
        #expect(exchange.writes.value.load(ordering: .relaxed) == 0)
    }

    @Test func anArchiveResolvesItsPassphraseOnlyForAnEncryptedRead() async throws {
        let configured = ProcessInfo.processInfo.environment["BIGIP_ARCHIVE_FIXTURES"]
        let fixtures = configured.map { URL(fileURLWithPath: $0) }
            ?? URL(fileURLWithPath: #filePath).deletingLastPathComponent()
                .appendingPathComponent("../../../../../bigip-archive-rs/fixtures").standardizedFileURL
        guard FileManager.default.fileExists(atPath: fixtures.path) else { return }
        let passphrase = try String(
            contentsOf: fixtures.appendingPathComponent("sample.passphrase"), encoding: .utf8)
        let lookups = Counter()
        let denied = Counter()
        let providers = Providers.inMemory.secrets { lookup in
            lookups.value.add(1, ordering: .relaxed)
            if denied.value.load(ordering: .relaxed) > 0 { throw PrivateResolverError() }
            return lookup.location == "archive-passphrase" ? passphrase : nil
        }
        let token = SecretToken("archive-passphrase")
        let plain = try Connection.file(fixtures.appendingPathComponent("sample.ucs").path)
        let encryptedURL = fixtures.appendingPathComponent("sample-encrypted.ucs")
        let encrypted = try Connection.file(encryptedURL.path)
        let bytes = try Connection.bytes(name: "snapshot", content: [UInt8](Data(contentsOf: encryptedURL)))
        let adaptor = try await Adaptor.open(
            [
                "plain": try ArchiveDriver(plain, format: .ucs, passphrase: token),
                "file": try ArchiveDriver(encrypted, format: .ucs, passphrase: token),
                "bytes": try ArchiveDriver(bytes, passphrase: token),
                "later": try ArchiveDriver(encrypted, passphrase: token),
                "wrong": try ArchiveDriver(encrypted, format: .qkview, passphrase: token),
            ], providers: providers)
        func load(_ authority: String) async throws {
            let device = try adaptor.device(authority)
            let key = try device.key(kind: "ltm/pool", path: "/Common/web_pool")
            #expect(try await device.load(keys: [key])[key]?.presence == .present)
        }
        try await load("plain")
        #expect(await code { try await load("wrong") } == "bigip.archive.format")
        #expect(lookups.value.load(ordering: .relaxed) == 0)
        for authority in ["file", "bytes", "file"] { try await load(authority) }
        #expect(lookups.value.load(ordering: .relaxed) == 2)
        denied.value.add(1, ordering: .relaxed)
        do {
            try await load("later")
            Issue.record("the denied read succeeded")
        } catch let error as BigipError {
            #expect(error.detail.code == "bigip.archive.decrypt")
            #expect(!String(reflecting: error).contains("private resolver message"))
        }
    }

    @Test func aListOfDriversTakesOnlyRestAndTmsh() async throws {
        let lab = try fixture()
        let mixed: [Driver] = [try RestDriver(.fixture(lab)), try ArchiveDriver(.bytes(name: "a.scf", content: []))]
        #expect(await code { _ = try await Adaptor.open(["east-a": mixed]) } == "bigip.adaptor.drivers")
        #expect(await code { _ = try await Adaptor.open(["east-a": [Driver]()]) } == "bigip.swift.argument")
        // A tmui driver is not a driver of the adaptor: it is an option of a REST or tmsh driver.
        // It logs in as the account of its connection, and the open does no I/O.
        let tmui = try TmuiDriver(.https("127.0.0.1:1", account: "admin"))
        let adaptor = try await Adaptor.open(["east-a": try RestDriver(.fixture(lab), tmui: tmui)])
        let key = try adaptor.device("east-a").key(kind: "ltm/pool", path: pool)
        #expect(try await adaptor.device("east-a").load(keys: [key])[key] != nil)
    }

    @Test func aConnectionRefusesWhatItCannotCarry() async throws {
        #expect(await code { _ = try Connection.https("admin:secret@bigip.example", account: "admin") }
            == "bigip.connection.authority")
        #expect(await code { _ = try Connection.ssh("bigip.example/x", account: "admin", knownHosts: "/dev/null") }
            == "bigip.connection.authority")
        for ca in [CaCertificates.pem("no certificate"), .file("/nonexistent/ca.pem")] {
            #expect(await code { _ = try Connection.https("bigip.example", account: "admin", ca: ca) }
                == "bigip.connection.ca")
        }
        let file = try Connection.file("/nonexistent/east-a.ucs")
        #expect(await code { _ = try Connection.shellOverRest(file) } == "bigip.connection.carrier")
        #expect(await code { _ = try Connection.asmShell(file) } == "bigip.connection.carrier")
        let https = try Connection.https("bigip.example:443", account: "admin")
        let tenant = try https.withAccount("tenant-op")
        #expect(try RestDriver(tenant).connection === tenant)
        _ = try TmshDriver(.ssh("bigip.example", account: "admin", knownHosts: "/dev/null"),
                           asm: .asmShell(.shellOverRest(https)), shell: .shellOverRest(https))
    }

    @Test func eachLoginAsksTheCredentials() async throws {
        let https = try Connection.https("127.0.0.1:1", account: "admin")
        let none = try await Adaptor.open(["east-a": try RestDriver(https)])
        let key = try none.device("east-a").key(kind: "ltm/pool", path: pool)
        #expect(await code { _ = try await none.device("east-a").load(keys: [key]) } == "bigip.credentials.none")

        let asked = Counter()
        let providers = Providers.inMemory.credentials { authority, account in
            asked.value.add(1, ordering: .relaxed)
            #expect(authority == "127.0.0.1:1" && account == "admin")
            return nil
        }
        let refused = try await Adaptor.open(["east-a": try RestDriver(https)], providers: providers)
        #expect(await code { _ = try await refused.device("east-a").load(keys: [key]) } == "bigip.credentials.failed")
        #expect(asked.value.load(ordering: .relaxed) > 0)
    }
}

@Test func tmshOverBashRequiresNativeSSH() throws {
    let ssh = try Connection.ssh("bigip.invalid", account: "admin", knownHosts: "known_hosts")
    _ = try TmshDriver(Connection.tmshOverBash(ssh))

    let https = try Connection.https("bigip.invalid", account: "admin")
    do {
        _ = try Connection.tmshOverBash(https)
        Issue.record("An HTTPS connection cannot carry tmsh over Bash")
    } catch {
        #expect(error.code == "bigip.connection.carrier")
    }
}

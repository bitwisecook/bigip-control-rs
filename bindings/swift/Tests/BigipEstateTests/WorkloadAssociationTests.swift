// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipEstate
import BigipTransport
import Testing

private typealias Associations = WorkloadAssociations

private actor LookupOnlyExchange: Exchange {
    private(set) var requests = 0

    func send(_ request: Request) async throws -> Response {
        requests += 1
        throw LookupFixtureError.unexpectedRequest
    }
}

private enum LookupFixtureError: Error, Equatable { case unexpectedRequest, provider }

private struct LookupFixture {
    let exchange = LookupOnlyExchange()
    let workload = Associations.WorkloadID(provider: "registry", name: "café 🚀 checkout")
    let key = Key(kind: "ltm/pool", name: "/Tenant/pool").part(kind: "ltm/pool/members", name: "/Tenant/a:443")

    var object: Associations.ObjectID { .init(authority: "east", key: key) }
    var match: Associations.Match { .init(workload: workload, object: object) }
    var source: Associations.Source { .init(source: "registry", revision: "r7", associations: [match]) }

    func estate() async throws -> CheckedEstate {
        let driver = try RestDriver(.exchange(exchange))
        let adaptor = try await Adaptor.open(drivers: ["east": driver, "west": driver])
        return try CheckedEstate(adaptor: adaptor)
    }
}

/// A provider that can remain suspended after cancellation until the fixture releases it.
private actor ResolverGate {
    private var released = false
    private var continuation: CheckedContinuation<Void, Never>?

    func wait() async {
        if !released {
            await withCheckedContinuation { continuation = $0 }
        }
    }

    func release() {
        released = true
        continuation?.resume()
        continuation = nil
    }
}

@Suite struct WorkloadAssociationTests {
    @Test func bothDirectionsPreserveSourceCoverageAndParentKeys() async throws {
        let fixture = LookupFixture()
        let workload = fixture.workload
        let object = fixture.object
        let candidate = Associations.Match(workload: workload, object: .init(authority: "west", key: fixture.key),
                                            ambiguity: "two owners")
        let complete = Associations.Source(source: "registry", revision: "r7", associations: [fixture.match, candidate])
        let partial = Associations.Source(source: "discovery", associations: [], partialReason: "offline")
        let estate = try await fixture.estate()

        let report = try await estate.workloadAssociations(.workload(workload)) { selected in
            #expect(selected == .workload(workload))
            let empty = try await estate.workloadAssociations(selected) { _ in [] }
            #expect(empty.sources.isEmpty)
            return [complete, partial]
        }
        #expect(report.lookup == .workload(workload))
        #expect(Set(report.sources) == [complete, partial])

        let reverse = try await estate.workloadAssociations(.object(object)) { selected in
            #expect(selected == .object(object))
            return [fixture.source]
        }
        #expect(reverse.lookup == .object(object))
        #expect(reverse.sources == [fixture.source])
        #expect(reverse.sources.first?.associations.first?.object.key.parent == fixture.key.parent)
        #expect(await fixture.exchange.requests == 0)
    }

    @Test func rejectsForeignOrInconsistentEvidenceAndPreservesProviderErrors() async throws {
        let fixture = LookupFixture()
        let estate = try await fixture.estate()
        let foreign = Associations.ObjectID(authority: "outside", key: fixture.key)
        await #expect(throws: BigipError.self) {
            try await estate.workloadAssociations(.object(foreign)) { _ in
                Issue.record("A foreign selector reached its resolver")
                return []
            }
        }
        do {
            _ = try await estate.workloadAssociations(.workload(fixture.workload)) { _ in
                let row = Associations.Match(workload: fixture.workload, object: foreign)
                return [.init(source: "registry", revision: "r7", associations: [row])]
            }
            Issue.record("Accepted a foreign authority in the returned evidence")
        } catch let error as BigipError {
            #expect(error.code == "bigip.adaptor.authority")
        }
        do {
            _ = try await estate.workloadAssociations(.workload(fixture.workload)) { _ in
                [fixture.source, fixture.source]
            }
            Issue.record("Accepted duplicate source evidence")
        } catch let error as BigipError {
            #expect(error.code == "bigip.observation.invalid")
        }
        do {
            _ = try await estate.workloadAssociations(.workload(fixture.workload)) { _ in
                throw LookupFixtureError.provider
            }
            Issue.record("Accepted a provider failure")
        } catch let error as Associations.ResolverFailure {
            #expect(error.native.code == "bigip.observation.invalid")
            #expect(error.underlying as? LookupFixtureError == .provider)
        }
        #expect(await fixture.exchange.requests == 0)
    }

    @Test(.timeLimit(.minutes(1))) func cancellationRetiresNativeAnswerBeforeLateProviderResponse() async throws {
        let fixture = LookupFixture()
        let estate = try await fixture.estate()
        let gate = ResolverGate()
        let entered = AsyncStream<Void>.makeStream()
        let cancelled = AsyncStream<Void>.makeStream()
        let retired = AsyncStream<Void>.makeStream()
        let task = Task {
            try await estate.workloadAssociations(.workload(fixture.workload)) { _ in
                await withTaskCancellationHandler {
                    entered.continuation.finish()
                    await gate.wait()
                    retired.continuation.finish()
                    return [fixture.source]
                } onCancel: {
                    cancelled.continuation.finish()
                }
            }
        }
        var started = entered.stream.makeAsyncIterator()
        _ = await started.next()
        task.cancel()
        await #expect(throws: CancellationError.self) { try await task.value }
        var stopped = cancelled.stream.makeAsyncIterator()
        _ = await stopped.next()
        await gate.release()
        var finished = retired.stream.makeAsyncIterator()
        _ = await finished.next()
        let subsequent = try await estate.workloadAssociations(.object(fixture.object)) { _ in [fixture.source] }
        #expect(subsequent.sources == [fixture.source])
        #expect(await fixture.exchange.requests == 0)
    }
}

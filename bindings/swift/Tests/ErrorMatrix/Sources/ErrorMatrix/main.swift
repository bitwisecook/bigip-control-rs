// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fails one exchange of the program in each way, for bindings/tests/test_error_matrix.py.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Synchronization

let poolName = "/P/checkout"
let web1 = "/P/web1:8443"

struct NoReply: Error {}

/// Sends each request to the fixture, except the one that fails.
final class Faulty: Exchange {
    let lab: FixtureDevice
    let method: String
    let path: String
    let apply: Bool
    let status: UInt16
    let body: String
    let sends = Atomic<Int>(0)

    init(lab: FixtureDevice, route: String, apply: Bool, status: UInt16, body: String) {
        self.lab = lab
        (method, path) = route == "rest-read" ? ("GET", "/mgmt/tm/ltm/pool") : ("PATCH", "/mgmt/tm/transaction/")
        self.apply = apply
        self.status = status
        self.body = body
    }

    func send(_ request: Request) async throws -> Response {
        guard request.method == method, request.target.contains(path) else { return try lab.answer(request) }
        sends.add(1, ordering: .relaxed)
        if apply { _ = try lab.answer(request) }
        if status == 0 { throw NoReply() }
        return Response(status: status, headers: [Header("Content-Type", "application/json")], body: Array(body.utf8))
    }
}

func result(_ work: () async throws -> String) async throws -> String {
    do {
        return try await work()
    } catch let error as BigipError {
        let detail = error.detail
        return [
            detail.kind, detail.errorClass, detail.code, detail.delivery ?? "", detail.retry, "\(detail.retryable)",
        ].joined(separator: ",")
    }
}

func ended(_ outcome: Outcome) -> String { outcome.committed ? "committed" : "unchanged" }

func write(_ adaptor: Adaptor, _ lab: FixtureDevice) async throws -> [String] {
    let device = try adaptor.device("east-a")
    let tx = try device.transaction()
    try tx.set(try device.key(kind: "ltm/pool", path: poolName), ["members", web1, "ratio"], to: 5)
    try await tx.load()
    var out = ["result=" + (try await result { ended(try await tx.commit()) })]
    out.append("applied=\(lab.ratio(pool: poolName, member: web1) == 5)")
    guard let run = tx.run else { fatalError("a commit has a run") }
    let state = try await run.status().state
    out.append("state=\(state)")
    if state == "in-doubt" {
        _ = try await adaptor.recover()
        let later = try await adaptor.run(run.id)
        out.append("recovered=" + (try await result { ended(try await later.outcome()) }))
        out.append("recovered_state=\(try await later.status().state)")
    }
    return out
}

func read(_ adaptor: Adaptor) async throws -> [String] {
    let device = try adaptor.device("east-a")
    let pool = try device.key(kind: "ltm/pool", path: poolName)
    return [
        "result="
            + (try await result {
                guard let found = try await device.load(keys: [pool])[pool] else { return "unknown" }
                return "\(found.presence)"
            })
    ]
}

while let line = readLine() {
    let fields = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
    let route = String(fields[0].prefix { $0 != "/" })
    let lab = try FixtureDevice.pool(poolName, members: [(web1, 2)])
    let exchange = Faulty(
        lab: lab, route: route, apply: fields[1] == "apply", status: UInt16(fields[2])!, body: fields[3])
    let adaptor = try await Adaptor.open(["east-a": try RestDriver(.exchange(exchange))])
    let out = try await route == "rest-read" ? read(adaptor) : write(adaptor, lab)
    print(([fields[0]] + out + ["sends=\(exchange.sends.load(ordering: .relaxed))"]).joined(separator: "\t"))
}

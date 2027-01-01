// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipErrors
import BigipTransport
import Foundation

private enum Refusal: Error { case attribution, unexpected }
private struct Failure: Error { let message: String }

private func require(_ condition: @autoclosure () -> Bool, _ message: String) throws {
    guard condition() else { throw Failure(message: message) }
}

private actor RetainedConnection {
    var value: TLSHandshake.Connection?

    func store(_ connection: TLSHandshake.Connection) { value = connection }
}

// Show that each path of a virtual server gives the new certificate. A local test server takes the
// place of the device.
private func run() async throws {
    try require(CommandLine.arguments.count == 4, "expected the loopback endpoint and two CA roots")
    try require(ProcessInfo.processInfo.environment["PATH"] == "", "expected empty PATH")
    let endpoint = CommandLine.arguments[1]
    let roots = Data(CommandLine.arguments[2].utf8)
    let otherRoots = Data(CommandLine.arguments[3].utf8)
    let trust = try TLSRollout.servingTrustRevision(caPEM: roots)
    let start = UInt64(Date().timeIntervalSince1970)
    let scope = String(repeating: "1", count: 64)
    let digest = String(repeating: "2", count: 64)
    // A path is one way to a certificate: a server name that an iRule selects, or the default
    // profile.
    let named = TLSRollout.Path(member: "lab2", listener: "/Common/shop",
                                selector: .iRule("/Common/choose"), serverName: "localhost")
    let fallback = TLSRollout.Path(member: "lab2", listener: "/Common/shop", selector: .defaultProfile)
    // The approval names each path, the certificate that must be there, and how old the evidence
    // can be.
    let required = [named, fallback].map {
        TLSRollout.Required(path: $0, selectorDigest: digest, verificationName: "localhost", trustRevision: trust)
    }
    func approval(_ leaf: TLSRollout.Leaf) -> TLSRollout.Request {
        TLSRollout.Request(generation: "order-1", scopeRevision: scope, expectedLeaf: leaf,
                           evidenceNotBefore: start, leafExpiresAt: start + 60,
                           maxEvidenceAge: 60, required: required)
    }
    // First approve a certificate that the server does not give.
    let wrong = TLSRollout.Leaf(serial: "2", sha256: String(repeating: "0", count: 64))
    let initial = approval(wrong)
    let retained = RetainedConnection()
    var proofs: [TLSRollout.Handshake] = []
    // Do one handshake for each path. The function tells which device answered.
    for path in [named, fallback] {
        let expectedSNI: TLSHandshake.SNI = path.serverName == nil ? .omit : .send
        let proof = try await TLSRollout.observeServing(initial, path: path, endpoint: endpoint,
                                                        caPEM: roots, timeout: .seconds(3)) { connection in
            try require(connection.handshake.sni == expectedSNI, "unexpected SNI")
            try require(connection.peer.port != connection.local.port, "unexpected live socket tuple")
            let budget = try await connection.remaining()
            try require(budget > .zero, "missing connection budget")
            await retained.store(connection)
            return TLSRollout.Attribution(member: path.member, selectorDigest: digest)
        }
        try require(proof.path == path && proof.servingMember == path.member, "scope lost from the receipt")
        try require(proof.chainVerified && proof.freshHandshake && proof.trustRevision == trust &&
                    proof.verifiedName == "localhost" && proof.leaf?.serial == "2", "incomplete TLS evidence")
        // The connection is closed after the function.
        if let socket = await retained.value {
            do {
                _ = try await socket.remaining()
                throw Failure(message: "the retained socket should have closed")
            } catch is BigipError {}
        }
        proofs.append(proof)
    }
    guard let leaf = proofs[0].leaf else { throw Failure(message: "missing decoded leaf") }
    // Compare the evidence with the approval and with the configuration of the device.
    func verify(_ request: TLSRollout.Request, _ proof: [TLSRollout.Handshake]) throws -> TLSRollout.Verification {
        let now = UInt64(Date().timeIntervalSince1970)
        let inventory = TLSRollout.Inventory(scopeRevision: scope, complete: true, selections: [named, fallback].map {
            TLSRollout.Configured(path: $0, observedAt: now, selectorDigest: digest, leaf: request.expectedLeaf)
        })
        return try TLSRollout.verify(request, inventory: inventory, handshakes: proof, now: now)
    }
    // The server gives another certificate, so the result is not complete.
    let held = try verify(initial, proofs)
    try require(held.selections.allSatisfy { $0.status == .wrongServedLeaf } && !held.complete, "wrong leaf passed")
    // Now approve the certificate that the server gives. All the paths pass.
    let accepted = try verify(approval(leaf), proofs)
    try require(accepted.complete, "fresh matching rollout did not verify")
    // The function can also say that it does not know the device. The path then does not pass.
    let unknown = try await TLSRollout.observeServing(initial, path: named, endpoint: endpoint,
                                                      caPEM: roots, timeout: .seconds(3)) { _ in .init() }
    try require(unknown.servingMember == nil && unknown.selectorDigest == nil, "unknown attribution was invented")
    let ambiguous = try verify(approval(leaf), [unknown, proofs[1]])
    try require(ambiguous.selections.first?.status == .unverifiedMember && !ambiguous.complete,
                "unknown member passed")

    // An error of the function goes to the caller.
    do {
        _ = try await TLSRollout.observeServing(initial, path: fallback, endpoint: endpoint,
                                                caPEM: roots, timeout: .seconds(3)) { _ in throw Refusal.attribution }
        throw Failure(message: "the callback refusal was accepted")
    } catch Refusal.attribution {}
    do {
        _ = try await TLSRollout.observeServing(initial, path: fallback, endpoint: endpoint,
                                                caPEM: otherRoots, timeout: .seconds(3)) { _ in throw Refusal.unexpected }
        throw Failure(message: "the wrong CA was accepted")
    } catch let error as BigipError {
        try require(error.detail.code == "bigip.transport.certificate", "unexpected trust refusal")
    }

    // The library refuses a path that is not in the approval, and opens no connection.
    let unscoped = TLSRollout.Path(member: "lab3", listener: named.listener, selector: named.selector,
                                   serverName: named.serverName)
    do {
        _ = try await TLSRollout.observeServing(initial, path: unscoped, endpoint: endpoint,
                                                caPEM: roots, timeout: .seconds(3)) { _ in throw Refusal.unexpected }
        throw Failure(message: "the unscoped path was accepted")
    } catch let error as BigipError {
        try require(error.detail.code == "bigip.c.argument", "unexpected scope refusal")
    }
    print(trust)
    print(leaf.sha256)
}

do {
    try await run()
} catch {
    FileHandle.standardError.write(Data("\(error)\n".utf8))
    exit(1)
}

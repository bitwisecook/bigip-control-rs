// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipErrors
import Foundation
import Testing

private let name = "checkout.fixture.example"

private func digest(_ text: String) -> String {
    let fixtureBytes = Array(text.utf8.prefix(32))
    let padded = fixtureBytes + Array(repeating: UInt8(0), count: 32 - fixtureBytes.count)
    return padded.map { String(format: "%02x", $0) }.joined()
}

private struct FleetRecord: Decodable {
    let replacementSerial: String
    let oneRecoveredOrder: Bool
    let initialSelectors: [RecordedPath]
    let held: Stage
    let verified: Stage

    struct RecordedPath: Decodable {
        let deviceId: String
        let virtualServer: String
        let selector: String

        func path() throws -> TLSRollout.Path {
            let kind: TLSRollout.Selector
            switch selector {
            case "sni": kind = .sni
            case "no-sni": kind = .defaultProfile
            case "irule": kind = .iRule("/Common/fixture")
            default: throw CocoaError(.fileReadCorruptFile)
            }
            return TLSRollout.Path(member: deviceId, listener: virtualServer, selector: kind,
                                   serverName: kind == .defaultProfile ? nil : name)
        }
    }

    struct Stage: Decodable {
        let complete: Bool
        let coverage: Coverage
        let proofs: [Proof]

        struct Coverage: Decodable {
            let inventoryRevision: String
        }

        struct Proof: Decodable {
            let selector: RecordedPath
            let configuredSerial: String
            let servedSerial: String
            let observedAt: UInt64
        }

        var revision: String {
            String(coverage.inventoryRevision.dropFirst("scope-v1:".count))
        }
    }

    static func load(_ file: String) throws -> Self {
        let directory = ProcessInfo.processInfo.environment["BIGIP_FIXTURES"].map { URL(fileURLWithPath: $0) }
            ?? URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .appendingPathComponent("../../../../fixtures").standardizedFileURL
        let data = try Data(contentsOf: directory.appendingPathComponent("tls/" + file))
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(Self.self, from: data)
    }

    func input(_ stage: Stage, epoch: UInt64 = 0)
        throws -> (TLSRollout.Request, TLSRollout.Inventory, [TLSRollout.Handshake], UInt64) {
        let trust = digest("fixture trust policy")
        // The published record supplies the serials and observation times. Other proof inputs are synthetic.
        func leaf(_ serial: String) -> TLSRollout.Leaf {
            TLSRollout.Leaf(serial: serial, sha256: digest(serial))
        }
        let start = try #require(held.proofs.map(\.observedAt).min())
        let end = try #require(verified.proofs.map(\.observedAt).max())
        let request = TLSRollout.Request(generation: replacementSerial, scopeRevision: held.revision,
            expectedLeaf: leaf(replacementSerial), evidenceNotBefore: start + epoch,
            leafExpiresAt: end + epoch + 1, maxEvidenceAge: 120, required: try initialSelectors.map {
                TLSRollout.Required(path: try $0.path(), selectorDigest: digest($0.selector),
                                    verificationName: name, trustRevision: trust)
            })
        let selections = try stage.proofs.map {
            TLSRollout.Configured(path: try $0.selector.path(), observedAt: $0.observedAt + epoch,
                selectorDigest: digest($0.selector.selector), leaf: leaf($0.configuredSerial))
        }
        let proofs = zip(stage.proofs, selections).map { raw, row in
            TLSRollout.Handshake(generation: replacementSerial, scopeRevision: stage.revision,
                path: row.path, servingMember: row.path.member, observedAt: row.observedAt,
                freshHandshake: true, leaf: leaf(raw.servedSerial), selectorDigest: row.selectorDigest,
                chainVerified: true, trustRevision: trust, verifiedName: name)
        }
        let inventory = TLSRollout.Inventory(scopeRevision: stage.revision, complete: true, selections: selections)
        return (request, inventory, proofs, try #require(selections.map(\.observedAt).max()))
    }
}

@Suite struct TLSRolloutTests {
    @Test(arguments: [
        "fleet-renewal-evidence.json",
        "fleet-default-sni-evidence.json",
    ])
    func replaysWrongLeafHoldAndVerifiedCoverage(_ filename: String) throws {
        let record = try FleetRecord.load(filename)
        let count = record.initialSelectors.count
        #expect(record.oneRecoveredOrder)
        #expect(count == (filename == "fleet-renewal-evidence.json" ? 4 : 6))

        let (heldRequest, heldInventory, heldProofs, heldAt) = try record.input(record.held)
        let held = try TLSRollout.verify(heldRequest, inventory: heldInventory, handshakes: heldProofs, now: heldAt)
        #expect(!held.complete)
        #expect(held.scopeHolds.isEmpty)
        #expect(held.selections.count == count)
        let mismatch = held.selections.filter { $0.status != .verified }
        #expect(mismatch.count == 1)
        #expect(mismatch.first?.path.member == "lab2")
        #expect(mismatch.first?.path.selector == .iRule("/Common/fixture"))
        #expect(mismatch.first?.status == .wrongServedLeaf)

        let (request, inventory, proofs, now) = try record.input(record.verified, epoch: 1 << 54)
        let verified = try TLSRollout.verify(request, inventory: inventory, handshakes: proofs, now: now)
        #expect(verified.complete)
        #expect(verified.evaluatedAt == now)
        #expect(verified.observedScopeRevision == inventory.scopeRevision)
        #expect(verified.reviewedScopeRevision == request.scopeRevision)
        #expect(verified.selections.map(\.path) == request.required.map(\.path))
        #expect(verified.selections.allSatisfy { $0.status == .verified })
        let defaults = verified.selections.filter { $0.path.selector == .defaultProfile }
        #expect(defaults.count == count - 4)
        #expect(defaults.allSatisfy { $0.path.serverName == nil })
    }

    @Test func reportsInventoryGapsAndTypedInputErrors() throws {
        let record = try FleetRecord.load("fleet-default-sni-evidence.json")
        let (request, inventory, proofs, now) = try record.input(record.verified)
        let partial = TLSRollout.Inventory(scopeRevision: inventory.scopeRevision, complete: false,
                                           selections: inventory.selections)
        let held = try TLSRollout.verify(request, inventory: partial,
            handshakes: proofs.filter { $0.path.selector != .defaultProfile }, now: now)
        #expect(held.scopeHolds == [.incompleteInventory])
        #expect(held.selections.filter { $0.status == .missingHandshake }.count == 2)

        for (generation, fingerprint) in [(request.generation, "wrong"), ("order\0other", request.expectedLeaf.sha256)] {
            let malformed = TLSRollout.Request(generation: generation, scopeRevision: request.scopeRevision,
                expectedLeaf: .init(serial: request.expectedLeaf.serial, sha256: fingerprint),
                evidenceNotBefore: request.evidenceNotBefore, leafExpiresAt: request.leafExpiresAt,
                maxEvidenceAge: request.maxEvidenceAge, required: request.required)
            do {
                _ = try TLSRollout.verify(malformed, inventory: inventory, handshakes: proofs, now: now)
                Issue.record("Expected an invalid rollout error")
            } catch {
                guard case .invalid = error else {
                    Issue.record("Unexpected rollout error \(error)")
                    continue
                }
            }
        }
    }
}

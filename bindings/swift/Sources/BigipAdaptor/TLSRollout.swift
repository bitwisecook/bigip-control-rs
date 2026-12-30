// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// Verify a fleet's configured leaf and independently observed served leaf.
public enum TLSRollout {
    /// How a path selects a certificate. An iRule or policy has a qualified object path.
    public enum Selector: Sendable, Hashable {
        case sni
        case defaultProfile
        case iRule(String)
        case ltmPolicy(String)
    }

    /// The physical member and qualified listener and the selection route.
    public struct Path: Sendable, Hashable {
        public let member: String
        public let listener: String
        public let selector: Selector
        /// The name sent as SNI. Omit it for a default-profile path without SNI.
        public let serverName: String?

        public init(member: String, listener: String, selector: Selector, serverName: String? = nil) {
            self.member = member
            self.listener = listener
            self.selector = selector
            self.serverName = serverName
        }
    }

    /// Leaf identity with a normalized hexadecimal serial and SHA-256 digest.
    public struct Leaf: Sendable, Hashable {
        public let serial: String
        public let sha256: String

        public init(serial: String, sha256: String) {
            self.serial = serial
            self.sha256 = sha256
        }
    }

    /// Reviewed selector and trust requirements, including the name to verify without SNI.
    public struct Required: Sendable, Hashable {
        public let path: Path
        public let selectorDigest: String
        public let verificationName: String
        public let trustRevision: String

        public init(path: Path, selectorDigest: String, verificationName: String, trustRevision: String) {
            self.path = path
            self.selectorDigest = selectorDigest
            self.verificationName = verificationName
            self.trustRevision = trustRevision
        }
    }

    /// The approved issuance, scope and evidence window. Times are whole Unix seconds.
    public struct Request: Sendable, Hashable {
        public let generation: String
        public let scopeRevision: String
        public let expectedLeaf: Leaf
        public let evidenceNotBefore: UInt64
        public let leafExpiresAt: UInt64
        public let maxEvidenceAge: UInt64
        public let required: [Required]

        public init(generation: String, scopeRevision: String, expectedLeaf: Leaf, evidenceNotBefore: UInt64,
                    leafExpiresAt: UInt64, maxEvidenceAge: UInt64, required: [Required]) {
            self.generation = generation
            self.scopeRevision = scopeRevision
            self.expectedLeaf = expectedLeaf
            self.evidenceNotBefore = evidenceNotBefore
            self.leafExpiresAt = leafExpiresAt
            self.maxEvidenceAge = maxEvidenceAge
            self.required = required
        }
    }

    /// The observed configuration for one path and its observation time in Unix seconds.
    public struct Configured: Sendable, Hashable {
        public let path: Path
        public let observedAt: UInt64
        public let selectorDigest: String?
        public let leaf: Leaf?

        public init(path: Path, observedAt: UInt64, selectorDigest: String? = nil, leaf: Leaf? = nil) {
            self.path = path
            self.observedAt = observedAt
            self.selectorDigest = selectorDigest
            self.leaf = leaf
        }
    }

    /// The observed revision, inventory coverage and configuration evidence.
    public struct Inventory: Sendable, Hashable {
        public let scopeRevision: String
        public let complete: Bool
        public let selections: [Configured]

        public init(scopeRevision: String, complete: Bool, selections: [Configured]) {
            self.scopeRevision = scopeRevision
            self.complete = complete
            self.selections = selections
        }
    }

    /// Independent handshake evidence. Omit fields the observer could not establish.
    public struct Handshake: Sendable, Hashable {
        public let generation: String
        public let scopeRevision: String
        public let path: Path
        public let servingMember: String?
        public let observedAt: UInt64
        public let freshHandshake: Bool
        public let leaf: Leaf?
        public let selectorDigest: String?
        public let chainVerified: Bool
        public let trustRevision: String?
        public let verifiedName: String?

        public init(generation: String, scopeRevision: String, path: Path, servingMember: String? = nil,
                    observedAt: UInt64, freshHandshake: Bool, leaf: Leaf? = nil, selectorDigest: String? = nil,
                    chainVerified: Bool, trustRevision: String? = nil, verifiedName: String? = nil) {
            self.generation = generation
            self.scopeRevision = scopeRevision
            self.path = path
            self.servingMember = servingMember
            self.observedAt = observedAt
            self.freshHandshake = freshHandshake
            self.leaf = leaf
            self.selectorDigest = selectorDigest
            self.chainVerified = chainVerified
            self.trustRevision = trustRevision
            self.verifiedName = verifiedName
        }
    }

    /// Independent evidence about the member and selector for the live socket.
    public struct Attribution: Sendable, Hashable {
        public let member: String?
        public let selectorDigest: String?

        public init(member: String? = nil, selectorDigest: String? = nil) {
            self.member = member
            self.selectorDigest = selectorDigest
        }
    }

    /// The trust revision to record for the approved PEM CA certificates.
    public static func servingTrustRevision(caPEM: Data) throws(BigipError) -> String {
        try requireABI()
        return try caPEM.withUnsafeBytes { buffer in
            Result { () throws(BigipError) in
                let roots = bigip_bytes(data: buffer.bindMemory(to: UInt8.self).baseAddress, length: buffer.count)
                var out: UnsafeMutablePointer<CChar>?
                try attempt { bigip_tls_serving_trust_revision(roots, &out, $0) }
                guard let out else { throw invalidReceipt }
                defer { bigip_text_free(out) }
                return String(cString: out)
            }
        }.get()
    }

    /// Collect a receipt for a reviewed path at an enrolled literal listening address.
    ///
    /// The async closure supplies independently observed member and selector
    /// evidence while the verified socket is still open. Leave unproved fields
    /// nil. Use the remaining socket budget for appliance reads. The socket
    /// closes on return, and closure errors propagate unchanged.
    public static func observeServing(
        _ request: Request, path: Path, endpoint: String, caPEM: Data, timeout: Duration,
        attribute: @escaping @Sendable (TLSHandshake.Connection) async throws -> Attribution
    ) async throws -> Handshake {
        let milliseconds = try TLSHandshake.validatedTimeout(endpoint, verificationName: "", timeout: timeout)
        let (proof, _) = try await TLSHandshake.inspectUsing({ connection in
            let observed = try await attribute(connection)
            try await connection.setServingAttribution(member: observed.member, selectorDigest: observed.selectorDigest)
        }, native: { callback, context in
            let arena = Arena()
            var approval = try request.native(arena)
            var selection = try path.native(arena)
            return try withExtendedLifetime(arena) {
                try caPEM.withUnsafeBytes { buffer in
                    let roots = bigip_bytes(data: buffer.bindMemory(to: UInt8.self).baseAddress, length: buffer.count)
                    let receipt = try make {
                        bigip_tls_observe_serving(&approval, &selection, endpoint, roots,
                                                  milliseconds, callback, context, $0, $1)
                    }
                    defer { bigip_tls_serving_receipt_free(receipt) }
                    var proof = bigip_tls_handshake_proof()
                    var leaf = bigip_tls_rollout_leaf()
                    return try withUnsafeMutablePointer(to: &leaf) { leaf in
                        guard bigip_tls_serving_receipt_get(receipt, &proof, leaf) else { throw invalidReceipt }
                        return try Handshake(proof)
                    }
                }
            }
        })
        return proof
    }

    fileprivate static var invalidReceipt: BigipError {
        .internal(ErrorDetail(code: "bigip.swift.tls-rollout-receipt", errorClass: "internal",
                              message: "the native collector did not supply the expected receipt fields"))
    }

    /// A fleet-wide reason to withhold completion.
    public enum ScopeHold: Sendable, Hashable {
        case emptyScope, invalidScope, outsideValidity, incompleteInventory, scopeRevisionChanged, unexpectedSelection
        case unknown(code: UInt32)

        fileprivate init(_ code: UInt32) {
            switch code {
            case BIGIP_TLS_SCOPE_EMPTY.rawValue: self = .emptyScope
            case BIGIP_TLS_SCOPE_INVALID.rawValue: self = .invalidScope
            case BIGIP_TLS_SCOPE_OUTSIDE_VALIDITY.rawValue: self = .outsideValidity
            case BIGIP_TLS_SCOPE_INCOMPLETE_INVENTORY.rawValue: self = .incompleteInventory
            case BIGIP_TLS_SCOPE_REVISION_CHANGED.rawValue: self = .scopeRevisionChanged
            case BIGIP_TLS_SCOPE_UNEXPECTED_SELECTION.rawValue: self = .unexpectedSelection
            default: self = .unknown(code: code)
            }
        }
    }

    /// Evidence classification for an approved path.
    public enum Status: Sendable, Hashable {
        case absentConfiguration, ambiguousConfiguration, staleConfiguration, unverifiedSelector, changedSelector
        case unknownConfiguredLeaf, wrongConfiguredLeaf, missingHandshake, unboundHandshake, staleHandshake
        case ambiguousHandshake, handshakeNotFresh, unverifiedMember, unverifiedTrust, unknownServedLeaf
        case wrongServedLeaf, verified
        case unknown(code: UInt32)

        fileprivate init(_ code: UInt32) {
            switch code {
            case BIGIP_TLS_SELECTION_ABSENT_CONFIGURATION.rawValue: self = .absentConfiguration
            case BIGIP_TLS_SELECTION_AMBIGUOUS_CONFIGURATION.rawValue: self = .ambiguousConfiguration
            case BIGIP_TLS_SELECTION_STALE_CONFIGURATION.rawValue: self = .staleConfiguration
            case BIGIP_TLS_SELECTION_UNVERIFIED_SELECTOR.rawValue: self = .unverifiedSelector
            case BIGIP_TLS_SELECTION_CHANGED_SELECTOR.rawValue: self = .changedSelector
            case BIGIP_TLS_SELECTION_UNKNOWN_CONFIGURED_LEAF.rawValue: self = .unknownConfiguredLeaf
            case BIGIP_TLS_SELECTION_WRONG_CONFIGURED_LEAF.rawValue: self = .wrongConfiguredLeaf
            case BIGIP_TLS_SELECTION_MISSING_HANDSHAKE.rawValue: self = .missingHandshake
            case BIGIP_TLS_SELECTION_UNBOUND_HANDSHAKE.rawValue: self = .unboundHandshake
            case BIGIP_TLS_SELECTION_STALE_HANDSHAKE.rawValue: self = .staleHandshake
            case BIGIP_TLS_SELECTION_AMBIGUOUS_HANDSHAKE.rawValue: self = .ambiguousHandshake
            case BIGIP_TLS_SELECTION_HANDSHAKE_NOT_FRESH.rawValue: self = .handshakeNotFresh
            case BIGIP_TLS_SELECTION_UNVERIFIED_MEMBER.rawValue: self = .unverifiedMember
            case BIGIP_TLS_SELECTION_UNVERIFIED_TRUST.rawValue: self = .unverifiedTrust
            case BIGIP_TLS_SELECTION_UNKNOWN_SERVED_LEAF.rawValue: self = .unknownServedLeaf
            case BIGIP_TLS_SELECTION_WRONG_SERVED_LEAF.rawValue: self = .wrongServedLeaf
            case BIGIP_TLS_SELECTION_VERIFIED.rawValue: self = .verified
            default: self = .unknown(code: code)
            }
        }
    }

    /// An evaluated path and outcome.
    public struct Selection: Sendable, Hashable {
        public let path: Path
        public let status: Status
    }

    /// An owned evaluation with selections in request order.
    public struct Verification: Sendable, Hashable {
        public let generation: String
        public let reviewedScopeRevision: String
        public let observedScopeRevision: String
        public let evaluatedAt: UInt64
        public let complete: Bool
        public let scopeHolds: [ScopeHold]
        public let selections: [Selection]

        fileprivate init(_ report: OpaquePointer) throws(BigipError) {
            var summary = bigip_tls_rollout_summary()
            guard bigip_tls_rollout_get_summary(report, &summary),
                  let generation = text(summary.generation),
                  let reviewed = text(summary.reviewed_scope_revision),
                  let observed = text(summary.observed_scope_revision) else {
                throw TLSRollout.invalidReport
            }
            self.generation = generation
            reviewedScopeRevision = reviewed
            observedScopeRevision = observed
            evaluatedAt = summary.evaluated_at
            complete = summary.complete
            scopeHolds = (0..<bigip_tls_rollout_hold_count(report)).map {
                ScopeHold(bigip_tls_rollout_hold_at(report, $0))
            }
            let count = bigip_tls_rollout_selection_count(report)
            var copied: [Selection] = []
            copied.reserveCapacity(count)
            for index in 0..<count {
                var row = bigip_tls_selection_verification()
                guard bigip_tls_rollout_selection_at(report, index, &row) else {
                    throw TLSRollout.invalidReport
                }
                copied.append(Selection(path: try Path(row.path), status: Status(row.status)))
            }
            selections = copied
        }
    }

    /// Reconcile approved paths with configuration and independent handshake receipts without I/O.
    ///
    /// Pass whole Unix seconds for `now`. A held evaluation returns `complete == false`.
    public static func verify(_ request: Request, inventory: Inventory, handshakes: [Handshake],
                              now: UInt64) throws(BigipError) -> Verification {
        let arena = Arena()
        let selections = try inventory.selections.map { (item) throws(BigipError) in
            try bigip_tls_configured_selection(path: item.path.native(arena), observed_at: item.observedAt,
                selector_digest: arena.rolloutOptionalString(item.selectorDigest), leaf: arena.rolloutLeaf(item.leaf))
        }
        let proofs = try handshakes.map { (item) throws(BigipError) in
            try bigip_tls_handshake_proof(generation: arena.rolloutString(item.generation),
                scope_revision: arena.rolloutString(item.scopeRevision), path: item.path.native(arena),
                serving_member: arena.rolloutOptionalString(item.servingMember), observed_at: item.observedAt,
                fresh_handshake: item.freshHandshake, leaf: arena.rolloutLeaf(item.leaf),
                selector_digest: arena.rolloutOptionalString(item.selectorDigest), chain_verified: item.chainVerified,
                trust_revision: arena.rolloutOptionalString(item.trustRevision),
                verified_name: arena.rolloutOptionalString(item.verifiedName))
        }
        var approved = try request.native(arena)
        var observed = try bigip_tls_configured_inventory(scope_revision: arena.rolloutString(inventory.scopeRevision),
            complete: inventory.complete, selections: arena.buffer(selections), selection_count: selections.count)
        let proofRows = arena.buffer(proofs)
        let report = try withExtendedLifetime(arena) { () throws(BigipError) in
            try make { bigip_tls_verify_rollout(&approved, &observed, proofRows, proofs.count, now, $0, $1) }
        }
        defer { bigip_tls_rollout_free(report) }
        return try Verification(report)
    }

    fileprivate static var invalidReport: BigipError {
        .internal(ErrorDetail(code: "bigip.swift.tls-rollout-report", errorClass: "internal",
                              message: "the native verifier did not supply the expected report fields"))
    }
}

private extension TLSRollout.Request {
    func native(_ arena: Arena) throws(BigipError) -> bigip_tls_rollout_request {
        let paths = try required.map { (item) throws(BigipError) in
            try bigip_tls_required_selection(path: item.path.native(arena),
                selector_digest: arena.rolloutString(item.selectorDigest),
                verification_name: arena.rolloutString(item.verificationName),
                trust_revision: arena.rolloutString(item.trustRevision))
        }
        return try bigip_tls_rollout_request(generation: arena.rolloutString(generation),
            scope_revision: arena.rolloutString(scopeRevision), expected_leaf: expectedLeaf.native(arena),
            evidence_not_before: evidenceNotBefore, leaf_expires_at: leafExpiresAt,
            max_evidence_age: maxEvidenceAge, required: arena.buffer(paths), required_count: paths.count)
    }
}

private extension TLSRollout.Handshake {
    init(_ raw: bigip_tls_handshake_proof) throws(BigipError) {
        guard let generation = text(raw.generation), let scopeRevision = text(raw.scope_revision) else {
            throw TLSRollout.invalidReceipt
        }
        let identity: TLSRollout.Leaf?
        if let leaf = raw.leaf?.pointee {
            guard let serial = text(leaf.serial), let sha256 = text(leaf.sha256) else {
                throw TLSRollout.invalidReceipt
            }
            identity = TLSRollout.Leaf(serial: serial, sha256: sha256)
        } else {
            identity = nil
        }
        try self.init(generation: generation, scopeRevision: scopeRevision, path: .init(raw.path),
                      servingMember: text(raw.serving_member), observedAt: raw.observed_at,
                      freshHandshake: raw.fresh_handshake, leaf: identity, selectorDigest: text(raw.selector_digest),
                      chainVerified: raw.chain_verified, trustRevision: text(raw.trust_revision),
                      verifiedName: text(raw.verified_name))
    }
}

private extension TLSRollout.Path {
    func native(_ arena: Arena) throws(BigipError) -> bigip_tls_serving_path {
        let value: UInt32
        let object: String?
        switch selector {
        case .sni: (value, object) = (BIGIP_TLS_SELECTOR_SNI.rawValue, nil)
        case .defaultProfile: (value, object) = (BIGIP_TLS_SELECTOR_DEFAULT_PROFILE.rawValue, nil)
        case let .iRule(name): (value, object) = (BIGIP_TLS_SELECTOR_IRULE.rawValue, name)
        case let .ltmPolicy(name): (value, object) = (BIGIP_TLS_SELECTOR_LTM_POLICY.rawValue, name)
        }
        return try bigip_tls_serving_path(member: arena.rolloutString(member), listener: arena.rolloutString(listener),
            selector: value, selector_object: arena.rolloutOptionalString(object),
            server_name: arena.rolloutOptionalString(serverName))
    }

    init(_ raw: bigip_tls_serving_path) throws(BigipError) {
        guard let member = text(raw.member), let listener = text(raw.listener) else {
            throw TLSRollout.invalidReport
        }
        let selector: TLSRollout.Selector
        switch (raw.selector, text(raw.selector_object)) {
        case (BIGIP_TLS_SELECTOR_SNI.rawValue, nil): selector = .sni
        case (BIGIP_TLS_SELECTOR_DEFAULT_PROFILE.rawValue, nil): selector = .defaultProfile
        case let (BIGIP_TLS_SELECTOR_IRULE.rawValue, name?): selector = .iRule(name)
        case let (BIGIP_TLS_SELECTOR_LTM_POLICY.rawValue, name?): selector = .ltmPolicy(name)
        default: throw TLSRollout.invalidReport
        }
        self.init(member: member, listener: listener, selector: selector, serverName: text(raw.server_name))
    }
}

private extension TLSRollout.Leaf {
    func native(_ arena: Arena) throws(BigipError) -> bigip_tls_rollout_leaf {
        try bigip_tls_rollout_leaf(serial: arena.rolloutString(serial), sha256: arena.rolloutString(sha256))
    }
}

private extension Arena {
    func rolloutString(_ value: String) throws(BigipError) -> UnsafePointer<CChar> {
        guard !value.utf8.contains(0) else {
            throw .invalid(ErrorDetail(code: "bigip.swift.tls-rollout-text", errorClass: "invalid",
                                       message: "TLS rollout text cannot contain a NUL"))
        }
        return cString(value)
    }

    func rolloutOptionalString(_ value: String?) throws(BigipError) -> UnsafePointer<CChar>? {
        guard let value else { return nil }
        return try rolloutString(value)
    }

    func rolloutLeaf(_ value: TLSRollout.Leaf?) throws(BigipError) -> UnsafePointer<bigip_tls_rollout_leaf>? {
        guard let value else { return nil }
        return try buffer([value.native(self)])
    }
}

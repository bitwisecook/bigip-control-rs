// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// An ownership claim of one object, in the journal of the adaptor. It is a value.
public struct Claim: Sendable, Hashable {
    public let authority: String
    /// The object.
    public let key: Key
    /// The owner, such as an application.
    public let owner: String
    /// The managed fields. Empty is the full object.
    public let managed: [String]
    /// The revision at the adoption, or nil when the source gave none.
    public let revision: UInt64?
    /// The digest of the object at the adoption.
    public let digest: String
    /// Who adopted.
    public let actor: String
    /// The approval, such as a change ticket.
    public let approval: String
    /// Seconds since 1970 of the adoption.
    public let at: UInt64

    init(borrowing claim: OpaquePointer) {
        authority = text(bigip_claim_authority(claim)) ?? ""
        key = Key(borrowing: bigip_claim_key(claim))
        owner = text(bigip_claim_owner(claim)) ?? ""
        managed = (0..<bigip_claim_managed_count(claim)).compactMap { text(bigip_claim_managed_at(claim, $0)) }
        var revision: UInt64 = 0
        self.revision = bigip_claim_revision(claim, &revision) ? revision : nil
        digest = text(bigip_claim_digest(claim)) ?? ""
        actor = text(bigip_claim_actor(claim)) ?? ""
        approval = text(bigip_claim_approval(claim)) ?? ""
        at = bigip_claim_at(claim)
    }

    /// The claim of each entry, nil for an object without one. Frees the claims.
    static func taking(_ claims: OpaquePointer) -> [Claim?] {
        defer { bigip_claims_free(claims) }
        return (0..<bigip_claims_count(claims)).map { index in
            bigip_claims_at(claims, index).map { Claim(borrowing: $0) }
        }
    }
}

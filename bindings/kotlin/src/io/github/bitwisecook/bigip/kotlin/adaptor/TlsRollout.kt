// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.TlsRollout as JvmRollout
import io.github.bitwisecook.bigip.errors.BigipException
import java.math.BigInteger
import java.util.Optional

/** Reconciles a fleet's configured certificate and independently observed served leaf. */
object TlsRollout {
    /** How the listener selects a certificate. */
    sealed interface Selector {
        /** Select the profile using the requested name. */
        data object Sni : Selector

        /** Exercise the default profile without sending a server name. */
        data object DefaultProfile : Selector

        /** Select by the reviewed iRule's qualified [path]. */
        data class IRule(val path: String) : Selector

        /** Select by the reviewed LTM policy's qualified [path]. */
        data class LtmPolicy(val path: String) : Selector
    }

    /** Physical member, qualified listener and selection route. Null [serverName] omits SNI. */
    data class Path(
        val member: String,
        val listener: String,
        val selector: Selector,
        val serverName: String? = null,
    )

    /** Normalized hexadecimal leaf [serial] and SHA-256 digest. */
    data class Leaf(val serial: String, val sha256: String)

    /** Reviewed requirements for one path, including a [verificationName] for a path without SNI. */
    data class Required(
        val path: Path,
        val selectorDigest: String,
        val verificationName: String,
        val trustRevision: String,
    )

    /** Approved issuance, scope and evidence window. Times are whole Unix seconds. */
    data class Request(
        val generation: String,
        val scopeRevision: String,
        val expectedLeaf: Leaf,
        val evidenceNotBefore: ULong,
        val leafExpiresAt: ULong,
        val maxEvidenceAge: ULong,
        val required: List<Required>,
    )

    /** Configuration observed for one path. Null digest or leaf means unavailable evidence. */
    data class Configured(
        val path: Path,
        val observedAt: ULong,
        val selectorDigest: String? = null,
        val leaf: Leaf? = null,
    )

    /** Configuration readback, its scope revision and whether the read covered that scope. */
    data class Inventory(
        val scopeRevision: String,
        val complete: Boolean,
        val selections: List<Configured>,
    )

    /** One independent handshake. Leave fields null when the observer could not establish them. */
    data class Handshake(
        val generation: String,
        val scopeRevision: String,
        val path: Path,
        val observedAt: ULong,
        val freshHandshake: Boolean,
        val chainVerified: Boolean,
        val servingMember: String? = null,
        val leaf: Leaf? = null,
        val selectorDigest: String? = null,
        val trustRevision: String? = null,
        val verifiedName: String? = null,
    )

    /** Fleet-wide reasons to withhold completion. */
    enum class ScopeHold {
        EMPTY_SCOPE,
        INVALID_SCOPE,
        OUTSIDE_VALIDITY,
        INCOMPLETE_INVENTORY,
        SCOPE_REVISION_CHANGED,
        UNEXPECTED_SELECTION,
    }

    /** Evidence outcome for an approved path. */
    enum class Status {
        ABSENT_CONFIGURATION,
        AMBIGUOUS_CONFIGURATION,
        STALE_CONFIGURATION,
        UNVERIFIED_SELECTOR,
        CHANGED_SELECTOR,
        UNKNOWN_CONFIGURED_LEAF,
        WRONG_CONFIGURED_LEAF,
        MISSING_HANDSHAKE,
        UNBOUND_HANDSHAKE,
        STALE_HANDSHAKE,
        AMBIGUOUS_HANDSHAKE,
        HANDSHAKE_NOT_FRESH,
        UNVERIFIED_MEMBER,
        UNVERIFIED_TRUST,
        UNKNOWN_SERVED_LEAF,
        WRONG_SERVED_LEAF,
        VERIFIED,
    }

    /** One evaluated path and its outcome. */
    data class Selection(val path: Path, val status: Status)

    /** An owned result with [selections] in approved path order. */
    data class Verification(
        val generation: String,
        val reviewedScopeRevision: String,
        val observedScopeRevision: String,
        val evaluatedAt: ULong,
        val complete: Boolean,
        val scopeHolds: List<ScopeHold>,
        val selections: List<Selection>,
    )

    /**
     * Reconcile the approved paths with configuration and independent handshake receipts without I/O.
     *
     * Pass whole Unix seconds for [now]. A held rollout returns [Verification.complete] as false.
     * @throws BigipException if the native verifier rejects malformed evidence.
     * @throws IllegalArgumentException if supplied text cannot be used as UTF-8 input.
     */
    fun verify(request: Request, inventory: Inventory, handshakes: List<Handshake>, now: ULong): Verification {
        val approved = JvmRollout.Request(
            request.generation, request.scopeRevision, request.expectedLeaf.toJvm(),
            request.evidenceNotBefore.toJvm(), request.leafExpiresAt.toJvm(), request.maxEvidenceAge.toJvm(),
            request.required.map { JvmRollout.Required(it.path.toJvm(), it.selectorDigest, it.verificationName, it.trustRevision) },
        )
        val configured = JvmRollout.Inventory(inventory.scopeRevision, inventory.complete, inventory.selections.map {
            JvmRollout.Configured(it.path.toJvm(), it.observedAt.toJvm(), Optional.ofNullable(it.selectorDigest),
                Optional.ofNullable(it.leaf?.toJvm()))
        })
        val proofs = handshakes.map {
            JvmRollout.Handshake(it.generation, it.scopeRevision, it.path.toJvm(), Optional.ofNullable(it.servingMember),
                it.observedAt.toJvm(), it.freshHandshake, Optional.ofNullable(it.leaf?.toJvm()),
                Optional.ofNullable(it.selectorDigest), it.chainVerified, Optional.ofNullable(it.trustRevision),
                Optional.ofNullable(it.verifiedName))
        }
        val report = JvmRollout.verify(approved, configured, proofs, now.toJvm())
        return Verification(
            report.generation(), report.reviewedScopeRevision(), report.observedScopeRevision(),
            report.evaluatedAt().toLong().toULong(), report.complete(),
            java.util.List.copyOf(report.scopeHolds().map { ScopeHold.valueOf(it.name) }),
            java.util.List.copyOf(report.selections().map { Selection(it.path().toKotlin(), Status.valueOf(it.status().name)) }),
        )
    }

    private fun ULong.toJvm() = BigInteger(toString())

    private fun Leaf.toJvm() = JvmRollout.Leaf(serial, sha256)

    private fun Path.toJvm(): JvmRollout.Path {
        val route = when (val kind = selector) {
            Selector.Sni -> JvmRollout.Profile.SNI
            Selector.DefaultProfile -> JvmRollout.Profile.DEFAULT
            is Selector.IRule -> JvmRollout.IRule(kind.path)
            is Selector.LtmPolicy -> JvmRollout.LtmPolicy(kind.path)
        }
        return JvmRollout.Path(member, listener, route, Optional.ofNullable(serverName))
    }

    private fun JvmRollout.Path.toKotlin(): Path {
        val route = when (val kind = checkNotNull(selector())) {
            JvmRollout.Profile.SNI -> Selector.Sni
            JvmRollout.Profile.DEFAULT -> Selector.DefaultProfile
            is JvmRollout.IRule -> Selector.IRule(kind.path())
            is JvmRollout.LtmPolicy -> Selector.LtmPolicy(kind.path())
        }
        return Path(member(), listener(), route, serverName().orElse(null))
    }
}

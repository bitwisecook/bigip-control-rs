// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.driver

import io.github.bitwisecook.bigip.driver.TcpEvidence as JavaTcpEvidence
import io.github.bitwisecook.bigip.model.Endpoint
import java.time.Instant

/** Inputs and owned evidence for an exact client-side TCP lookup. */
object TcpEvidence {
    /** Enrolled physical appliance and its reviewed software. */
    data class Identity(val member: String, val version: String, val build: String) {
        internal fun java() = JavaTcpEvidence.Identity(member, version, build)
    }

    /** Client and listener endpoints, with explicit route domains on lookup inputs. */
    data class Tuple(val client: Endpoint, val listener: Endpoint) {
        internal fun java() = JavaTcpEvidence.Tuple(client, listener)
    }

    /** Approved floating group, local CM device and complete peer list. */
    data class Owner(val group: String, val local: String, val members: List<String>) {
        internal fun java() = JavaTcpEvidence.Owner(group, local, members)
    }

    /** Checks on both sides of the lookup. Virtual and group names are fully qualified. */
    sealed interface Scope {
        data object Exact : Scope
        data class Owned(val owner: Owner) : Scope
        data class LocalListener(val virtualServer: String, val virtualAddress: String) : Scope
        data class FloatingListener(val virtualServer: String, val virtualAddress: String, val owner: Owner) : Scope
    }

    /** Result of a complete scoped read. A unique row may omit either server-side endpoint. */
    sealed interface Match {
        data object Absent : Match
        data class Unique(val clientSide: Tuple, val translatedSource: Endpoint?, val origin: Endpoint?) : Match
        data class Ambiguous(val count: Long) : Match
    }

    /** Owned evidence, including the exact wall time recorded immediately before dispatch. */
    data class Sample(val device: Identity, val query: Tuple, val observedAt: Instant, val match: Match)

    internal fun java(scope: Scope): JavaTcpEvidence.Scope = when (scope) {
        Scope.Exact -> JavaTcpEvidence.Exact()
        is Scope.Owned -> JavaTcpEvidence.Owned(scope.owner.java())
        is Scope.LocalListener -> JavaTcpEvidence.LocalListener(scope.virtualServer, scope.virtualAddress)
        is Scope.FloatingListener ->
            JavaTcpEvidence.FloatingListener(scope.virtualServer, scope.virtualAddress, scope.owner.java())
    }

    internal fun sample(native: JavaTcpEvidence.Sample): Sample {
        val device = native.device()
        val match = when (val value = checkNotNull(native.match())) {
            is JavaTcpEvidence.Absent -> Match.Absent
            is JavaTcpEvidence.Unique -> Match.Unique(
                value.clientSide().tuple(), value.translatedSource().orElse(null), value.origin().orElse(null),
            )
            is JavaTcpEvidence.Ambiguous -> Match.Ambiguous(value.count())
        }
        return Sample(Identity(device.member(), device.version(), device.build()), native.query().tuple(), native.observedAt(), match)
    }

    private fun JavaTcpEvidence.Tuple.tuple() = Tuple(client(), listener())
}

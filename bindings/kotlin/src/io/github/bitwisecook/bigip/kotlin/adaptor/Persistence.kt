// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.PersistenceCount as JavaCount
import io.github.bitwisecook.bigip.adaptor.PersistenceQuery as JavaQuery
import io.github.bitwisecook.bigip.model.Address
import io.github.bitwisecook.bigip.kotlin.profile.ConnectionLookupSample
import java.time.Instant

/** An exact selector for a scoped persistence count. */
sealed interface PersistenceQuery {
    /** The selected IP address and optional BIG-IP route domain. */
    val address: Address

    /** Matches records associated with one client address. */
    data class Client(override val address: Address) : PersistenceQuery

    /** Matches records associated with one node address. */
    data class Node(override val address: Address) : PersistenceQuery

    /** Matches records associated with an exact member of a fully qualified [pool]. */
    data class PoolMember(val pool: String, override val address: Address, val port: UShort) : PersistenceQuery
}

internal fun PersistenceQuery.toJava(): JavaQuery = when (this) {
    is PersistenceQuery.Client -> JavaQuery.Client(address)
    is PersistenceQuery.Node -> JavaQuery.Node(address)
    is PersistenceQuery.PoolMember -> JavaQuery.PoolMember(pool, address, port.toInt())
}

/** A complete scoped count from a verified physical member and running build. */
data class PersistenceCount(
    val device: ConnectionLookupSample.Member,
    val query: PersistenceQuery,
    val readStartedAt: Instant,
    val records: ULong,
) {
    internal constructor(result: JavaCount) : this(
        result.device().let { ConnectionLookupSample.Member(it.member(), it.version(), it.build()) },
        when (val scope: JavaQuery = result.query()) {
            is JavaQuery.Client -> PersistenceQuery.Client(scope.address())
            is JavaQuery.Node -> PersistenceQuery.Node(scope.address())
            is JavaQuery.PoolMember -> PersistenceQuery.PoolMember(scope.pool(), scope.address(), scope.port().toUShort())
        },
        result.readStartedAt(),
        result.records().toLong().toULong(),
    )
}

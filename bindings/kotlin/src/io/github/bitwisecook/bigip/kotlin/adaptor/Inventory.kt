// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.InventoryScan as JavaInventoryScan
import io.github.bitwisecook.bigip.adaptor.InventorySet as JavaInventorySet
import io.github.bitwisecook.bigip.adaptor.InventorySnapshot as JavaInventorySnapshot
import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.Observation
import io.github.bitwisecook.bigip.adaptor.RestInventory
import io.github.bitwisecook.bigip.adaptor.InventorySearch as JavaInventorySearch
import io.github.bitwisecook.bigip.adaptor.Value
import java.util.Optional
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CompletionException
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.future.await
import kotlinx.coroutines.suspendCancellableCoroutine

/** Wait for an owned result, releasing it if coroutine cancellation wins delivery. */
@OptIn(ExperimentalCoroutinesApi::class)
@Suppress("DEPRECATION")
internal suspend fun <T : AutoCloseable> CompletableFuture<T>.awaitOwned(): T =
    suspendCancellableCoroutine { continuation ->
        continuation.invokeOnCancellation { cancel(false) }
        whenComplete { value, thrown ->
            if (thrown != null) {
                val cause = (thrown as? CompletionException)?.cause ?: thrown
                continuation.resumeWithException(cause)
            } else {
                continuation.resume(value) { value.close() }
            }
        }
    }

/** A local inventory selection. Null fields keep all fields and an empty list keeps identity and provenance. */
data class InventoryQuery(val kind: String, val partition: String? = null, val fields: List<String>? = null) {
    internal fun java() = JavaInventoryScan.Query(kind, Optional.ofNullable(partition), Optional.ofNullable(fields))
}

/**
 * Search a pinned revision with all [criteria] required. Null [fields] keeps all observed fields,
 * and an empty list keeps identity and provenance.
 */
data class InventorySearch(
    val criteria: List<Criterion>,
    val kind: String? = null,
    val partition: String? = null,
    val fields: List<String>? = null,
) {
    /** One predicate against an observed object. */
    sealed interface Criterion {
        data class Name(val text: String, val maxEdits: UByte = 0u) : Criterion
        data class Equals(val field: String, val value: Value) : Criterion
        data class TextContains(val field: String, val text: String) : Criterion
        data class OpaqueContains(val field: String, val text: String) : Criterion
        data class Null(val field: String) : Criterion
        data class Unset(val field: String) : Criterion
        /** The numeric IP excludes a port and route domain. A null field searches all observed fields. */
        data class Address(val ip: String, val field: String? = null, val domain: RouteDomain = RouteDomain.Any) :
            Criterion
    }

    /** Compare the route domain as written in the observation. */
    sealed interface RouteDomain {
        data object Any : RouteDomain
        data object Unqualified : RouteDomain
        data class Exact(val id: UInt) : RouteDomain
    }

    internal fun java() = JavaInventorySearch(
        criteria.map { it.java() }, Optional.ofNullable(kind), Optional.ofNullable(partition), Optional.ofNullable(fields),
    )

    private fun Criterion.java(): JavaInventorySearch.Criterion = when (this) {
        is Criterion.Name -> JavaInventorySearch.Name(text, maxEdits.toInt())
        is Criterion.Equals -> JavaInventorySearch.Field(field, JavaInventorySearch.Equals(value))
        is Criterion.TextContains -> JavaInventorySearch.Field(field, JavaInventorySearch.TextContains(text))
        is Criterion.OpaqueContains -> JavaInventorySearch.Field(field, JavaInventorySearch.OpaqueContains(text))
        is Criterion.Null -> JavaInventorySearch.Field(field, JavaInventorySearch.FieldState.NULL)
        is Criterion.Unset -> JavaInventorySearch.Field(field, JavaInventorySearch.FieldState.UNSET)
        is Criterion.Address -> JavaInventorySearch.Address(ip, Optional.ofNullable(field), when (val selector = domain) {
            RouteDomain.Any -> JavaInventorySearch.WrittenDomain.ANY
            RouteDomain.Unqualified -> JavaInventorySearch.WrittenDomain.UNQUALIFIED
            is RouteDomain.Exact -> JavaInventorySearch.ExactDomain(selector.id.toLong())
        })
    }
}

/** A pinned view across related REST captures from one verified member. */
class InventorySnapshot internal constructor(private val java: JavaInventorySnapshot) : AutoCloseable {
    val authority get() = java.authority()
    val member get() = java.member()
    val version get() = java.version()
    val build get() = java.build()
    val readAt get() = java.readAt()

    /** Returns the exact captured observation when available. */
    fun observation(key: Key): Observation? = java.observation(key).orElse(null)

    /** Resolves a direct configuration link within the captured view. */
    fun link(key: Key, field: String): InventoryLink {
        val link = java.link(key, field)
        val state = when (checkNotNull(link.state()) { "Inventory link had no state" }) {
            JavaInventorySnapshot.LinkState.RESOLVED -> InventoryLink.State.RESOLVED
            JavaInventorySnapshot.LinkState.NOT_CONFIGURED -> InventoryLink.State.NOT_CONFIGURED
            JavaInventorySnapshot.LinkState.NOT_FOUND -> InventoryLink.State.NOT_FOUND
            JavaInventorySnapshot.LinkState.NOT_LOADED -> InventoryLink.State.NOT_LOADED
        }
        return InventoryLink(state, link.target().orElse(null))
    }

    /** Indexes a local query. The scan can outlive the snapshot. */
    suspend fun scan(query: InventoryQuery): InventoryScan = InventoryScan(java.scan(query.java()).awaitOwned())

    /** Searches this revision locally. The returned scan owns its continuation scope. */
    suspend fun search(query: InventorySearch): InventoryScan = InventoryScan(java.search(query.java()).awaitOwned())

    override fun close() = java.close()
}

/** One exact collection in an inventory set's original plan. */
data class InventoryScope(val kind: String, val partition: String) {
    internal fun java() = JavaInventorySet.Scope(kind, partition)
}

/** A fixed plan with a connection to one verified REST member. */
class InventorySet internal constructor(private val java: JavaInventorySet) : AutoCloseable {
    /** Rereads selected scopes. Cancellation during a native wait leaves the previous revision available. */
    suspend fun refresh(scopes: List<InventoryScope>) {
        java.refresh(scopes.map { it.java() }).await()
    }

    /** Opens the current immutable view for local queries. */
    suspend fun snapshot(): InventorySnapshot = InventorySnapshot(java.snapshot().awaitOwned())

    /** Copies one retained collection's observations and capture time without device I/O. */
    fun projection(scope: InventoryScope): RestInventory = java.projection(scope.java())

    /** Releases the set. Retained snapshots and projections remain usable. */
    override fun close() = java.close()
}

/** A direct relationship and the evidence for resolving it. */
data class InventoryLink(val state: State, val target: Observation?) {
    /** Whether the captured evidence resolves the link. */
    enum class State {
        RESOLVED,
        NOT_CONFIGURED,
        NOT_FOUND,
        NOT_LOADED,
    }
}

/** The continuation of one exact scan. */
class InventoryCursor internal constructor(internal val java: JavaInventoryScan.Cursor) : AutoCloseable {
    override fun close() = java.close()
}

/** Owned observations. A null next cursor marks exhaustion of the local scan. */
class InventoryPage internal constructor(private val java: JavaInventoryScan.Page) : AutoCloseable {
    val rows: List<Observation> = java.rows()
    val next: InventoryCursor? = java.next().orElse(null)?.let(::InventoryCursor)

    /** Releases the continuation. Rows stay readable. */
    override fun close() = java.close()
}

/** An owned, local query over a pinned view. */
class InventoryScan internal constructor(private val java: JavaInventoryScan) : AutoCloseable {
    /** Whether the source proves collection coverage. */
    val hasCoverage: Boolean get() = java.hasCoverage()

    /** Whether both scans see the same pinned revision. */
    fun sharesRevision(other: InventoryScan): Boolean = java.sharesRevision(other.java)

    /** Returns a bounded page. Cancelling leaves the input cursor available for retry. */
    suspend fun page(limit: Int, after: InventoryCursor? = null): InventoryPage =
        InventoryPage(java.page(limit, after?.java).awaitOwned())

    override fun close() = java.close()
}

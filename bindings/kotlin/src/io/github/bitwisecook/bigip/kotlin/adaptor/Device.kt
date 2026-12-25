// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.AccountAccess
import io.github.bitwisecook.bigip.adaptor.Adoption
import io.github.bitwisecook.bigip.adaptor.AsyncDevice
import io.github.bitwisecook.bigip.adaptor.CacheStatus
import io.github.bitwisecook.bigip.adaptor.Claim
import io.github.bitwisecook.bigip.adaptor.DeviceIdentity
import io.github.bitwisecook.bigip.adaptor.FastApplication
import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.LoadOptions
import io.github.bitwisecook.bigip.adaptor.View
import io.github.bitwisecook.bigip.model.Kinds
import io.github.bitwisecook.bigip.model.Ref
import io.github.bitwisecook.bigip.model.Target
import io.github.bitwisecook.bigip.model.TypedObject
import kotlinx.coroutines.future.await
import java.util.Optional
import kotlin.reflect.KClass
import kotlin.time.Duration
import kotlin.time.Instant
import kotlin.time.toJavaDuration
import kotlin.time.toKotlinInstant

/** A device of an adaptor. More than one coroutine can use it. */
class Device internal constructor(private val device: AsyncDevice) {
    /** The authority. */
    val authority: String get() = device.authority()

    /** Returns the key of an object. No I/O. */
    fun key(kind: String, path: String): Key = device.key(kind, path)

    /** Loads objects into a view. */
    suspend fun load(options: LoadOptions): View = device.load(options).await()

    /**
     * Loads every object of some classes, such as `load(Virtual::class, follow = listOf("pool"))`.
     * [follow] has paths of links with the catalogue names of the fields: the view then also has the
     * objects at their ends. Set [whole] if the account sees every partition: a missing object is
     * then absent. With [partial], a kind that the device refuses does not fail the load, and
     * `view.refused()` has it. [maxAge] is the greatest age of an answer from a cache: null is the limit
     * of the cache, and zero makes the device answer.
     */
    suspend fun load(
        vararg types: KClass<out TypedObject>,
        follow: List<String> = emptyList(),
        whole: Boolean = false,
        partial: Boolean = false,
        maxAge: Duration? = null,
    ): View = load(LoadOptions(types.map { Kinds.of(it.java) }, emptyList(), follow, whole, partial, limit(maxAge)))

    /** Loads objects by name, such as `load(ref<Pool>("/Common/web"))`. */
    suspend fun load(
        vararg targets: Target,
        follow: List<String> = emptyList(),
        whole: Boolean = false,
        maxAge: Duration? = null,
    ): View = load(LoadOptions(emptyList(), targets.map { it.ref() }, follow, whole, false, limit(maxAge)))

    /** Loads every object of some kinds by their catalogue names, such as `ltm/pool`. */
    suspend fun load(vararg kinds: String): View = load(LoadOptions.kinds(*kinds))

    /** Loads objects by key. */
    suspend fun load(vararg keys: Key): View = load(LoadOptions.keys(keys.toList()))

    /** Reads the name of each object of a class, such as `names(Pool::class)`, without its settings. A cache can answer. */
    suspend fun <T : TypedObject> names(type: KClass<T>): List<Ref<T>> = device.names(type.java).await()

    /** Reads the key of each object of a kind, such as `ltm/pool`, without its settings. A cache can answer. */
    suspend fun names(kind: String): List<Key> = device.names(kind).await()

    /** Returns the status of each cache in the driver, an inner cache before the outer one. No I/O. */
    fun caches(): List<CacheStatus> = device.caches()

    /** Empties each cache of the device, for example after a change in the Configuration utility. */
    fun clearCaches() = device.clearCaches()

    /** Returns the version of the device, from one read. An archive throws `UnsupportedException`. */
    suspend fun identity(): DeviceIdentity = device.identity().await()

    /** Returns what the account of the driver can do, or null if the source has no account. */
    suspend fun access(): AccountAccess? = device.access().await().orElse(null)

    /** Returns a JSON statistics facet joined to [view], a view loaded from this device. */
    suspend fun statistics(view: View, kind: String): String = device.statistics(view, kind).await()

    /**
     * Returns a new transaction. No I/O. A second submit with the same request ID finds the same run.
     * With [owner], it changes objects for that owner: a claim of another owner is a blocker. Without
     * one, it changes only unclaimed objects.
     */
    fun transaction(requestId: String? = null, owner: String? = null): Transaction {
        val tx = if (requestId == null) device.transaction() else device.transaction(requestId)
        try {
            if (owner != null) tx.setOwner(owner)
        } catch (failure: Throwable) {
            tx.close()
            throw failure
        }
        return Transaction(tx)
    }

    /**
     * Runs a block on a new transaction, and then frees it. An exception discards the draft. A run that
     * the block submitted continues.
     */
    suspend fun <T> transaction(
        requestId: String? = null,
        owner: String? = null,
        block: suspend Transaction.() -> T,
    ): T = transaction(requestId, owner).use { it.block() }

    /**
     * Records ownership claims of existing objects, with no change to their fields: the live revision,
     * the [managed] fields (none is the full object), the [actor] and the [approval]. With [expected],
     * each object must be as that view read it. All claims are written, or none.
     */
    suspend fun adopt(
        keys: List<Key>,
        owner: String,
        actor: String,
        approval: String,
        managed: List<String> = emptyList(),
        expected: View? = null,
    ): List<Claim> =
        device.adopt(keys, Adoption(owner, managed, actor, approval, Optional.ofNullable(expected))).await()

    /** The ownership claim of each key, or null. Reads the journal only. */
    fun claims(keys: List<Key>): List<Claim?> = device.claims(keys).map { it.orElse(null) }

    /** Ends the management of objects by their owner, and leaves the objects in place. Journal only. */
    fun relinquish(keys: List<Key>, owner: String, actor: String, approval: String): List<Claim> =
        device.relinquish(keys, owner, actor, approval)

    /** Drafts a Declarative API workload from JSON. No I/O. */
    fun declaredWorkload(document: String, owner: String, requestId: String? = null): Transaction =
        Transaction(device.declaredWorkload(document, owner, requestId))

    /**
     * Plans the deployment of one [tenant] of an AS3 [declaration] in JSON. AS3 owns the full partition of
     * the tenant, and deletes each object that is there and not in the declaration. The declaration has a
     * token in place of each secret, such as `{"secret": "probe", "version": "1"}`. Call
     * [Transaction.compare] before the preview or the commit. No I/O.
     */
    fun as3Workload(declaration: String, tenant: String, owner: String, requestId: String? = null): Transaction =
        Transaction(device.as3Workload(declaration, tenant, owner, requestId))

    /** Plans the removal of an AS3 tenant with each object in its partition. No I/O. */
    fun as3Retirement(tenant: String, owner: String, requestId: String? = null): Transaction =
        Transaction(device.as3Retirement(tenant, owner, requestId))

    /**
     * Renders a template of FAST on the device. The [request] is JSON with `name` and `parameters`. FAST
     * makes no application, and gets a marker in place of each secret.
     */
    suspend fun fastRender(request: String): FastApplication = device.fastRender(request).await()

    /**
     * Plans the deployment of an application that FAST rendered. AS3 deploys it with the other
     * applications of the tenant, as the device has them. No I/O.
     */
    fun fastWorkload(application: FastApplication, owner: String, requestId: String? = null): Transaction =
        Transaction(device.fastWorkload(application, owner, requestId))

    /**
     * Plans the removal of one [application] of FAST. The others of the tenant stay. The last one goes
     * with [as3Retirement]. No I/O.
     */
    fun fastRetirement(tenant: String, application: String, owner: String, requestId: String? = null): Transaction =
        Transaction(device.fastRetirement(tenant, application, owner, requestId))

    /** Returns a transaction from the stored form of a preview. Qualify reads again. */
    fun restore(stored: String): Transaction = Transaction(device.restore(stored))
}

private fun limit(maxAge: Duration?): Optional<java.time.Duration> = Optional.ofNullable(maxAge?.toJavaDuration())

/**
 * The time of the oldest answer in the view, or null for an archive or a view that the program made.
 * Without a cache, it is the time of the load.
 */
val View.readAt: Instant? get() = readAt().map { it.toKotlinInstant() }.orElse(null)

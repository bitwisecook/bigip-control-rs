// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.Adoption
import io.github.bitwisecook.bigip.adaptor.AsyncDevice
import io.github.bitwisecook.bigip.adaptor.Claim
import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.LoadOptions
import io.github.bitwisecook.bigip.adaptor.View
import kotlinx.coroutines.future.await
import java.util.Optional

/** A device of an adaptor. More than one coroutine can use it. */
class Device internal constructor(private val device: AsyncDevice) {
    /** The authority. */
    val authority: String get() = device.authority()

    /** Returns the key of an object. No I/O. */
    fun key(kind: String, path: String): Key = device.key(kind, path)

    /** Loads objects into a view. */
    suspend fun load(options: LoadOptions): View = device.load(options).await()

    /** Loads every object of a kind. */
    suspend fun load(kind: String): View = load(LoadOptions.kind(kind))

    /** Loads objects by key. */
    suspend fun load(vararg keys: Key): View = load(LoadOptions.keys(keys.toList()))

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

    /** Returns a transaction from the stored form of a preview. Qualify reads again. */
    fun restore(stored: String): Transaction = Transaction(device.restore(stored))
}

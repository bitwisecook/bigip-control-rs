// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin

import io.github.bitwisecook.bigip.adaptor.Adoption
import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor
import io.github.bitwisecook.bigip.adaptor.AsyncDevice
import io.github.bitwisecook.bigip.adaptor.AsyncOutcome
import io.github.bitwisecook.bigip.adaptor.AsyncPrepared
import io.github.bitwisecook.bigip.adaptor.AsyncRun
import io.github.bitwisecook.bigip.adaptor.AsyncTransaction
import io.github.bitwisecook.bigip.adaptor.Claim
import io.github.bitwisecook.bigip.adaptor.Desired
import io.github.bitwisecook.bigip.adaptor.Draft
import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.LoadOptions
import io.github.bitwisecook.bigip.adaptor.Preview
import io.github.bitwisecook.bigip.adaptor.RunStatus
import io.github.bitwisecook.bigip.adaptor.Value
import io.github.bitwisecook.bigip.adaptor.View
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.model.Edit
import io.github.bitwisecook.bigip.secret.SecretToken
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.future.await
import java.util.Optional

/**
 * The front door for Kotlin: each call that does I/O is a `suspend fun`. A cancellation of the
 * coroutine ends that wait. Before the admission, it also ends the request: the core sends no
 * change, and there is no run. After the admission, the run continues, and [Transaction.run] has
 * it. A failure is an unchecked [BigipException].
 *
 * ```kotlin
 * Adaptor.open(mapOf("east-a" to Profile.driver(driver))).use { adaptor ->
 *     val device = adaptor.device("east-a")
 *     val pool = device.key("ltm/pool", "/Common/web")
 *     device.transaction {
 *         set(pool, listOf("members", "/Common/web1:80", "ratio"), 5)
 *         load()
 *         commit()
 *     }
 * }
 * ```
 */
class Adaptor private constructor(private val adaptor: AsyncAdaptor) : AutoCloseable {
    /** Returns the device of an authority. No I/O. */
    fun device(authority: String): Device = Device(adaptor.device(authority))

    /** Finds a run by its ID, from this or another process. */
    suspend fun run(id: String): Run = Run(adaptor.run(id).await())

    /** Continues each run of the journal that has no final outcome, and gives their statuses. */
    suspend fun recover(): List<RunStatus> = adaptor.recover().await()

    /**
     * Frees the adaptor. A device, a transaction or a run that it gave stays usable, so the scope of
     * its drivers and resolvers stays open until nothing uses them.
     */
    override fun close() = adaptor.close()

    companion object {
        /** Opens an adaptor. Drivers and resolvers run in the scope of the adaptor. */
        fun open(profiles: Map<String, Profile>, providers: Providers = Providers.inMemory()): Adaptor {
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
            try {
                val java = AsyncAdaptor.open(profiles.mapValues { it.value.java(scope) }, providers.java(scope), Direct)
                return Adaptor(java)
            } catch (failure: Throwable) {
                scope.cancel()
                throw failure
            }
        }
    }
}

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

    /** Returns a transaction from the stored form of a preview. Qualify reads again. */
    fun restore(stored: String): Transaction = Transaction(device.restore(stored))
}

/** A transaction: a draft bound to a device and its journal. The edits do no I/O. */
class Transaction internal constructor(private val tx: AsyncTransaction) : AutoCloseable {
    /** The request ID. */
    val requestId: String get() = tx.requestId()

    /** The run, from admission. It stays after a cancellation of a wait after the admission. */
    val run: Run? get() = tx.run().map(::Run).orElse(null)

    /**
     * Returns the typed edit of an object, such as `edit(pool, ::PoolEdit)`. No I/O. The generated
     * `edit(target)` of each kind that the library can manage calls it.
     */
    fun <E : Edit> edit(key: Key, make: (Draft, Key) -> E): E = make(tx, key)

    /** Sets a field. A path names it, such as `listOf("members", "/Common/web1:80", "ratio")`. */
    fun set(key: Key, path: List<String>, value: Value) = tx.set(key, path, value)

    /** Sets a field to a whole number. */
    fun set(key: Key, path: List<String>, value: Long) = tx.set(key, path, value)

    /** Sets a field to text. */
    fun set(key: Key, path: List<String>, value: String) = tx.set(key, path, value)

    /** Sets a flag. */
    fun set(key: Key, path: List<String>, value: Boolean) = tx.set(key, path, value)

    /** Gives a field back its default. */
    fun clear(key: Key, path: List<String>) = tx.clear(key, path)

    /** Marks a value that another resource gives later. */
    fun pending(key: Key, path: List<String>, source: String) = tx.pending(key, path, source)

    /** Creates an object with these fields. */
    fun add(key: Key, fields: Map<String, Desired>) = tx.add(key, fields)

    /** Deletes an object. */
    fun delete(key: Key) = tx.delete(key)

    /**
     * Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes into
     * effect: `copy` or `in-place`. With `in-place` the store and the apply run before the switch,
     * and [Preview.inPlace] lists the owner. No I/O.
     */
    fun activation(key: Key, mode: String) = tx.activation(key, mode)

    /** Makes each managed field have its desired value. Null [managed] manages exactly the fields of [desired]. */
    fun converge(key: Key, desired: Map<String, Desired>, managed: Collection<String>? = null) =
        tx.converge(key, desired, managed)

    /** Sets a field for a secret to a token. Only the driver gets the value. */
    fun secret(key: Key, path: List<String>, token: SecretToken) = tx.secret(key, path, token)

    /** The stored form of the preview, as JSON with no secret. */
    fun stored(): String = tx.stored()

    /** Every reason why the end result of the edits is not valid. No I/O. */
    fun check(): List<BigipException> = tx.check()

    /** The preview of the edits on the baseline. No I/O. */
    fun preview(): Preview = tx.preview()

    /** Accepts the steps that [Preview.irreversible] lists. Else a commit refuses them. No I/O. */
    fun acceptIrreversible() = tx.acceptIrreversible()

    /**
     * Accepts an ordered plan: a change that no single driver carries runs as the groups that
     * [Preview.groups] lists, each in its own native transaction, not as one switch. Else a commit
     * refuses it with `bigip.plan.ordered`. No I/O.
     */
    fun acceptOrdered() = tx.acceptOrdered()

    /** Refuses each step that has no inverse, also after an accept. No I/O. */
    fun forbidIrreversible() = tx.forbidIrreversible()

    /** Reads the baseline of each object that the edits name. */
    suspend fun load() {
        tx.load().await()
    }

    /** Reads the footprint again and checks it. No effect. */
    suspend fun qualify(): Preview = tx.qualify().await()

    /** Qualifies, admits with the request ID, and gives the run without a wait. */
    suspend fun submit(): Run = Run(tx.submit().await())

    /** Submits, then waits for the outcome. */
    suspend fun commit(): Outcome = Outcome(tx.commit().await())

    /**
     * Sets how long a prepared transaction waits for the program, in seconds. When this time is
     * over, the run aborts. No I/O.
     */
    fun setHoldLimit(seconds: Long) = tx.setHoldLimit(seconds)

    /**
     * Locks, runs each step before the switch, and stops before it. The [Prepared] renews the
     * locks until its commit, its stop, its close or the hold limit.
     */
    suspend fun prepare(): Prepared = Prepared(tx.prepare().await())

    /** Frees the transaction. A draft without a submit is discarded. A submitted run continues. */
    override fun close() = tx.close()
}

/** A durable run. */
class Run internal constructor(private val run: AsyncRun) {
    /** The run ID, which [Adaptor.run] finds from another process. */
    val id: String get() = run.id()

    /** The status, from the journal only. */
    suspend fun status(): RunStatus = run.status().await()

    /** Continues the run until it has an outcome or is in doubt. A cancellation stops the wait only. */
    suspend fun outcome(): Outcome = Outcome(run.outcome().await())

    /** Asks the core to stop the run at the next safe point. */
    suspend fun stop(): RunStatus = run.stop().await()

    override fun toString(): String = "Run[$id]"
}

/**
 * A transaction that ran each step before its switch and holds its locks. A commit or a stop uses
 * it up. A second use fails with `bigip.prepare.done`. Close it to free the native memory. Without
 * a commit or a stop, its locks expire, and the hold limit aborts the run.
 */
class Prepared internal constructor(private val prepared: AsyncPrepared) : AutoCloseable {
    /** The run. Its status is `prepared` until the commit or the stop. */
    val run: Run get() = Run(prepared.run())

    /** The qualified preview that the run prepared. */
    val preview: Preview get() = prepared.preview()

    /** Sends the switch, then waits for the outcome. */
    suspend fun commit(): Outcome = Outcome(prepared.commit().await())

    /** Aborts the run before the switch and gives up the locks. */
    suspend fun stop(): RunStatus = prepared.stop().await()

    /** Frees the native memory. It does not stop the run. */
    override fun close() = prepared.close()

    override fun toString(): String = "Prepared[${run.id}]"
}

/** The outcome of a run. */
class Outcome internal constructor(private val outcome: AsyncOutcome) {
    /** True when the run committed, false when the device already had the values. */
    val committed: Boolean get() = outcome.committed()

    /** The attempt that committed, or null. */
    val attempt: String? get() = outcome.attempt().orElse(null)

    /** The run of the outcome. */
    val run: Run get() = Run(outcome.run())

    /** Accepts the steps of the revert that have no inverse. No I/O. */
    fun acceptIrreversible() = outcome.acceptIrreversible()

    /** Accepts a revert that runs as ordered groups. No I/O. */
    fun acceptOrdered() = outcome.acceptOrdered()

    /** Refuses each step of the revert that has no inverse, also after an accept. No I/O. */
    fun forbidIrreversible() = outcome.forbidIrreversible()

    /** Restores the values before the run, in a new transaction. */
    suspend fun revert(): Outcome = Outcome(outcome.revert().await())

    override fun toString(): String = "Outcome[committed=$committed]"
}

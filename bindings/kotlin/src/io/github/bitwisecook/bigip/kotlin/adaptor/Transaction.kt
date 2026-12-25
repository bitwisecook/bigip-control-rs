// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.AsyncPrepared
import io.github.bitwisecook.bigip.adaptor.AsyncTransaction
import io.github.bitwisecook.bigip.adaptor.Desired
import io.github.bitwisecook.bigip.adaptor.Draft
import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.Preview
import io.github.bitwisecook.bigip.adaptor.RunStatus
import io.github.bitwisecook.bigip.adaptor.TenantReview
import io.github.bitwisecook.bigip.adaptor.Value
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.model.Target
import io.github.bitwisecook.bigip.secret.SecretToken
import kotlinx.coroutines.future.await

/** A transaction: a draft bound to a device and its journal. The edits do no I/O. */
class Transaction internal constructor(private val tx: AsyncTransaction) : AutoCloseable {
    /** The request ID. */
    val requestId: String get() = tx.requestId()

    /** The run, from admission. It stays after a cancellation of a wait after the admission. */
    val run: Run? get() = tx.run().map(::Run).orElse(null)

    internal val draft: Draft get() = tx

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

    /** Creates an object, such as `add(ref<Pool>("/Common/web"), fields)`. */
    fun add(target: Target, fields: Map<String, Desired>) = tx.add(target, fields)

    /** Deletes an object. */
    fun delete(target: Target) = tx.delete(target)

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

    /**
     * Compares each AS3 tenant with the device, and reads the baselines as [load] does. AS3 makes and
     * removes objects of its own for a comparison, and a protected input goes to the device. So the
     * account needs permission to change it.
     */
    suspend fun compare() {
        tx.compare().await()
    }

    /** What the last [compare] found for each AS3 tenant. No I/O. */
    fun tenantReviews(): List<TenantReview> = tx.tenantReviews()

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

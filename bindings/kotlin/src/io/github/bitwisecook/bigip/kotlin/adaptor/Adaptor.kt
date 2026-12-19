// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor
import io.github.bitwisecook.bigip.adaptor.RunStatus
import io.github.bitwisecook.bigip.errors.BigipException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.future.await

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

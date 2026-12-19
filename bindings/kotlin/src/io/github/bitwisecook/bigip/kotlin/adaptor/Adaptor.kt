// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor
import io.github.bitwisecook.bigip.adaptor.RunStatus
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.driver.Driver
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
 * val https = Connection.https("bigip.example:443", "admin")
 * val providers = Providers.inMemory().credentials { _, account -> vault.password(account) }
 * Adaptor.open(mapOf("east-a" to RestDriver(https)), providers).use { adaptor ->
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
     * its resolvers and credentials functions stays open until nothing uses them.
     */
    override fun close() = adaptor.close()

    companion object {
        /**
         * Opens an adaptor for one driver, or a list of drivers in order, for each authority, such as
         * `listOf(TmshDriver(ssh), RestDriver(https))`. A read uses the next driver only when the one
         * before it did not send. A write goes through the first driver that carries the whole
         * change. When no driver carries it, it runs as the ordered groups that `preview().groups()`
         * lists, which need [Transaction.acceptOrdered]. A list takes only REST and tmsh drivers:
         * else the open fails with `bigip.adaptor.drivers`. Resolvers and credentials functions run
         * in the scope of the adaptor.
         */
        fun open(drivers: Map<String, Iterable<Driver>>, providers: Providers = Providers.inMemory()): Adaptor {
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
            try {
                val java = AsyncAdaptor.open(drivers.mapValues { entry -> entry.value.map { it.java } },
                    providers.java(scope), Direct)
                return Adaptor(java)
            } catch (failure: Throwable) {
                scope.cancel()
                throw failure
            }
        }
    }
}

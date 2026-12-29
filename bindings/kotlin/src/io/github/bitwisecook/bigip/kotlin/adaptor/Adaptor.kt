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
 * Opens a driver or driver list for each authority and gives access to its device and runs.
 *
 * Use [openDrivers] to register one owned [Driver] per
 * <a href="../../../../python-api/glossary.html#term-Authority">authority</a>.
 * The adaptor retains the registered driver. [device] selects an authority synchronously
 * without reading it. [Device.load] suspends while it loads a view.
 *
 * Use [run] to reopen one known run from its journal. This suspends but sends no device request.
 * [Run.outcome] can contact the device to continue that run. Use [recover] when you intend to
 * continue unfinished runs across the adaptor's writable devices.
 *
 * <a id="kotlin-adaptor-layers"></a>
 *
 * <a href="../../../../docs/design/layers.html#control-layer-diagram"><img src="../../../../docs/guides/control-layers.svg" alt="The adaptor connects the model to its driver and transport."/></a>
 *
 * <a href="../../../../docs/design/layers.html#the-adaptor">Adaptor architecture</a> ·
 * <a href="../../../../docs/design/async-calls.html#kotlin">Kotlin waits</a> ·
 * <a href="../../../../bindings/kotlin/README.html">Kotlin manual</a>
 *
 * <a id="kotlin-load-pool-example"></a>
 *
 * ## Open a fixture and load one pool
 *
 * In an active coroutine, give the adaptor an in-memory `fixture` with the checkout
 * pool. The call to `load` suspends. Reading the observation uses that view.
 *
 * ```kotlin
 * Adaptor.open(mapOf("east-a" to RestDriver(Connection.fixture(fixture)))).use { adaptor ->
 *     val device = adaptor.device("east-a")
 *     val key = device.key("ltm/pool", "/P/checkout")
 *     val view = device.load(key)
 *     println(view.observation(key).orElseThrow().presence())
 * }
 * ```
 *
 * Expect `PRESENT`. Run the <a href="../../../../bindings/kotlin/docs/core-workflow.html#run-the-fixture">complete Kotlin pool fixture</a>
 * to read, change and restore the member.
 */
class Adaptor private constructor(private val adaptor: AsyncAdaptor) : AutoCloseable {
    /** Returns the device of an authority. No I/O. */
    fun device(authority: String): Device = Device(adaptor.device(authority))

    /** Opens a checked estate using this adaptor's authorities and journal. No I/O. */
    fun estate(): CheckedEstate = CheckedEstate(adaptor.estate())

    /** Finds a run by its ID, from this or another process. */
    suspend fun run(id: String): Run = Run(adaptor.run(id).await())

    /**
     * Suspends while continuing unfinished runs for this adaptor's writable devices.
     * Recovery can also clear locks and fences left by finished runs.
     * Use [run] and [Run.outcome] to continue one known run.
     *
     * <a href="../../../../bindings/kotlin/docs/errors-and-recovery.html#rehearse-a-lost-reply">Run the journal recovery fixture</a>.
     */
    suspend fun recover(): List<RunStatus> = adaptor.recover().await()

    /**
     * Frees the adaptor. A device, a transaction or a run that it gave stays usable, so the scope of
     * its resolvers and credentials functions stays open until nothing uses them.
     */
    override fun close() = adaptor.close()

    companion object {
        /**
         * Opens an adaptor with one managed driver per authority. Use [Driver.ordered] to
         * combine drivers, and [Driver.cached] to attach an observation cache.
         *
         * @param drivers one driver per authority
         * @param providers the journal, secrets and credentials
         */
        fun openDrivers(drivers: Map<String, Driver>, providers: Providers = Providers.inMemory()): Adaptor =
            open(drivers, providers)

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

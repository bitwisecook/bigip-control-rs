// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.driver

import io.github.bitwisecook.bigip.adaptor.RestInventory
import io.github.bitwisecook.bigip.driver.InventoryRequest as JavaInventoryRequest
import io.github.bitwisecook.bigip.kotlin.adaptor.InventorySnapshot
import io.github.bitwisecook.bigip.kotlin.adaptor.InventorySet
import io.github.bitwisecook.bigip.kotlin.adaptor.awaitOwned
import io.github.bitwisecook.bigip.kotlin.adaptor.Providers
import io.github.bitwisecook.bigip.driver.ArchiveDriver as JavaArchiveDriver
import io.github.bitwisecook.bigip.driver.ArchiveFormat
import io.github.bitwisecook.bigip.driver.Driver as JavaDriver
import io.github.bitwisecook.bigip.driver.RestDriver as JavaRestDriver
import io.github.bitwisecook.bigip.driver.RestMethod
import io.github.bitwisecook.bigip.driver.TmctlDriver as JavaTmctlDriver
import io.github.bitwisecook.bigip.driver.TmshDriver as JavaTmshDriver
import io.github.bitwisecook.bigip.driver.TmuiDriver as JavaTmuiDriver
import io.github.bitwisecook.bigip.kotlin.profile.ConnectionLookup
import io.github.bitwisecook.bigip.kotlin.profile.ConnectionLookupSample
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.secret.SecretToken
import io.github.bitwisecook.bigip.transport.RestResponse
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.runInterruptible
import kotlin.time.Duration
import kotlin.time.toJavaDuration
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.future.await

/**
 * A driver of the adaptor. Create a leaf over a [Connection] or use [ordered]
 * to combine drivers as one managed driver. Register it with
 * [io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor.openDrivers].
 * [io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor.open] accepts existing maps
 * with a driver or a list for each authority.
 *
 * <a id="kotlin-driver-composition"></a>
 *
 * <a href="../../../../docs/design/api/adaptor.html#driver-composition-diagram"><img src="../../../../docs/design/diagrams/driver-composition.svg" alt="One authority has a driver tree with an optional cache."/></a>
 *
 * Keep the outer handle in a `use` block until you register it. The adaptor retains its
 * own reference. [io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor.device] selects the
 * authority synchronously. A read such as [io.github.bitwisecook.bigip.kotlin.adaptor.Device.load]
 * suspends and uses fresh evidence.
 *
 * <a href="../../../../bindings/kotlin/docs/core-workflow.html#run-the-fixture">Run the Kotlin pool fixture with a REST driver</a>.
 */
sealed class Driver : Iterable<Driver> {
    /** The connection of a leaf. A composed driver has no direct connection. */
    abstract val connection: Connection

    /**
     * The name that a leaf got, or null. Without a name, the source of a fact is the type of the driver,
     * such as `rest`. An authority cannot have two drivers with one name, and the journal keeps the name
     * for a recovery. A composed driver has no name.
     */
    open val name: String? get() = null

    internal abstract val java: JavaDriver

    override fun iterator(): Iterator<Driver> = listOf(this).iterator()

    /**
     * Retains this driver in an observation cache. Use
     * [io.github.bitwisecook.bigip.kotlin.adaptor.Device.loadKept] to allow cached evidence.
     * Default loads and checked changes use fresh evidence.
     *
     * @param maxAge oldest allowed answer, rounded down to milliseconds
     * @param maxBytes approximate byte limit. Zero keeps no answers.
     */
    fun cached(maxAge: Duration, maxBytes: Long): ComposedDriver {
        require(maxAge.isFinite() && !maxAge.isNegative()) { "Maximum age must be finite and non-negative" }
        return ComposedDriver(java.cached(maxAge.toJavaDuration(), maxBytes))
    }

    companion object {
        /**
         * Creates one managed driver without contacting the source. It retains its children.
         * Primary reads fall back after a refusal to send. Checked writes use the first route
         * that carries the whole change.
         */
        fun ordered(drivers: List<Driver>): ComposedDriver = ComposedDriver(JavaDriver.ordered(drivers.map { it.java }))
    }
}

/**
 * Owns one managed driver without a direct transport. An adaptor or cache that retains
 * this driver can keep using its own reference after [close].
 */
class ComposedDriver internal constructor(override val java: JavaDriver.Composed) : Driver(), AutoCloseable {
    override val connection: Connection
        get() = throw UnsupportedOperationException("The composed driver has no direct connection")

    override fun close() = java.close()
}

/** One exact partition and catalogue kind with field projection and explicit row limits. */
data class InventoryRequest(
    val authority: String,
    val kind: String,
    val partition: String,
    val fields: List<String> = emptyList(),
    val pageSize: Int = 100,
    val maxRows: Int = 1000,
) {
    internal fun java() = JavaInventoryRequest(authority, kind, partition, fields, pageSize, maxRows)
}

/** The iControl REST driver, for reads and writes, with the [tmui] driver of the same device as an option. */
class RestDriver(
    override val connection: Connection,
    val tmui: TmuiDriver? = null,
    override val name: String? = null,
) : Driver() {
    override val java: JavaRestDriver = JavaRestDriver(connection.java).let { rest ->
        val withTmui = tmui?.let { rest.withTmui(it.java) } ?: rest
        name?.let(withTmui::withName) ?: withTmui
    }

    /**
     * Reads one bounded connection table. Every row must match each selector.
     * Coroutine cancellation ends the native wait. A reply that cannot prove
     * the scope throws [io.github.bitwisecook.bigip.errors.IntegrityException].
     */
    suspend fun lookupConnections(
        query: ConnectionLookup, providers: Providers = Providers.inMemory(),
    ): ConnectionLookupSample = coroutineScope {
        val nativeQuery = query.java()
        val credentials = providers.java(this)
        runInterruptible(Dispatchers.IO) {
            ConnectionLookupSample(java.lookupConnections(nativeQuery, credentials))
        }
    }

    /**
     * Inspects a read-only REST catalogue route. Returns the response even for HTTP error
     * statuses. Supply path parameters in template order and leave path and query values
     * unencoded. Cancellation ends the native wait.
     */
    suspend fun inspect(
        method: RestMethod,
        route: String,
        parameters: List<String> = emptyList(),
        query: Map<String, String> = emptyMap(),
        providers: Providers = Providers.inMemory(),
    ): RestResponse = coroutineScope {
        java.inspectAsync(method, route, parameters, query, providers.java(this)).await()
    }

    /** Reads selected running fields for discovery. Cancellation ends the native wait. */
    suspend fun inventory(request: InventoryRequest, providers: Providers = Providers.inMemory()): RestInventory =
        coroutineScope { java.inventory(request.java(), providers.java(this)).await() }

    /** Reads one verified RRD window over a trusted connection with REST shell access. */
    suspend fun rrdHistory(query: RrdQuery, providers: Providers = Providers.inMemory()): RrdSample =
        coroutineScope { RrdSample(java.rrdHistory(query.java(), providers.java(this)).await(), query) }
    /** Captures related projections in one owned snapshot. Cancellation ends the native wait. */
    suspend fun inventorySnapshot(
        projections: List<InventoryRequest>, providers: Providers = Providers.inMemory(),
    ): InventorySnapshot = coroutineScope {
        InventorySnapshot(java.inventorySnapshot(projections.map { it.java() }, providers.java(this)).awaitOwned())
    }

    /** Captures a fixed plan. Later refreshes retain the same connection and credential callbacks. */
    suspend fun inventorySet(
        projections: List<InventoryRequest>, providers: Providers = Providers.inMemory(),
    ): InventorySet =
        InventorySet(java.inventorySet(projections.map { it.java() }, providers.javaForConnection()).awaitOwned())
}

/**
 * The tmsh driver, for reads and writes. The options are the [tmui] driver, a carrier of the
 * `/mgmt/tm/asm` routes such as [Connection.asmShell], and a [shell] for ZoneRunner.
 */
class TmshDriver(
    override val connection: Connection,
    val tmui: TmuiDriver? = null,
    val asm: Connection? = null,
    val shell: Connection? = null,
    override val name: String? = null,
) : Driver() {
    override val java: JavaTmshDriver = JavaTmshDriver(connection.java).let { tmsh ->
        val withTmui = tmui?.let { tmsh.withTmui(it.java) } ?: tmsh
        val withAsm = asm?.let { withTmui.withAsm(it.java) } ?: withTmui
        val withShell = shell?.let { withAsm.withShell(it.java) } ?: withAsm
        name?.let(withShell::withName) ?: withShell
    }

    /**
     * Reads one exact TCP tuple with the selected physical member, owner or listener checks.
     * Coroutine cancellation cancels the native call. The read uses credentials without opening a journal.
     */
    suspend fun tcpConnection(
        query: TcpEvidence.Tuple,
        expected: TcpEvidence.Identity,
        timeout: Duration,
        scope: TcpEvidence.Scope = TcpEvidence.Scope.Exact,
        providers: Providers = Providers.inMemory(),
    ): TcpEvidence.Sample = coroutineScope {
        ensureActive()
        val answer = java.tcpConnection(query.java(), expected.java(), TcpEvidence.java(scope),
            providers.java(this), timeout.toJavaDuration()).await()
        TcpEvidence.sample(answer)
    }

    /**
     * Verifies TLS and reads the unique protected TCP row while the socket remains open.
     * Coroutine cancellation cancels the native call. The handshake and management reads share a timeout.
     */
    suspend fun observeTlsListener(
        probe: TcpEvidence.TlsProbe,
        expected: TcpEvidence.Identity,
        scope: TcpEvidence.Scope,
        providers: Providers = Providers.inMemory(),
    ): TcpEvidence.TlsListenerObservation = coroutineScope {
        ensureActive()
        val observed = java.observeTlsListener(probe.java(), expected.java(), TcpEvidence.java(scope),
            providers.java(this)).await()
        TcpEvidence.tlsListener(observed)
    }

}

/** The tmctl statistics driver over a shell connection. Pair it with a REST or tmsh driver. */
class TmctlDriver(override val connection: Connection, override val name: String? = null) : Driver() {
    override val java: JavaTmctlDriver = JavaTmctlDriver(connection.java).let { tmctl ->
        name?.let(tmctl::withName) ?: tmctl
    }
}

/**
 * The archive driver (UCS, SCF or QKView): read-only. It is not part of a list of drivers. Without a
 * [format] it infers one. The resolver of the providers gives the [passphrase] of an encrypted UCS
 * when the first read opens the file.
 */
class ArchiveDriver(
    override val connection: Connection,
    val format: ArchiveFormat? = null,
    val passphrase: SecretToken? = null,
    override val name: String? = null,
) : Driver() {
    override val java: JavaArchiveDriver = JavaArchiveDriver(connection.java).let { archive ->
        val withFormat = format?.let(archive::withFormat) ?: archive
        val withPassphrase = passphrase?.let(withFormat::withPassphrase) ?: withFormat
        name?.let(withPassphrase::withName) ?: withPassphrase
    }
}

/** The tmui driver over an HTTPS connection, for the `tmui` option of a REST or tmsh driver. */
class TmuiDriver(val connection: Connection) {
    internal val java: JavaTmuiDriver = JavaTmuiDriver(connection.java)
}

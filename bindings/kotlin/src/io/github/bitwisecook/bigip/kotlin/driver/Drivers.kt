// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.driver

import io.github.bitwisecook.bigip.driver.ArchiveDriver as JavaArchiveDriver
import io.github.bitwisecook.bigip.driver.ArchiveFormat
import io.github.bitwisecook.bigip.driver.Driver as JavaDriver
import io.github.bitwisecook.bigip.driver.RestDriver as JavaRestDriver
import io.github.bitwisecook.bigip.driver.TmctlDriver as JavaTmctlDriver
import io.github.bitwisecook.bigip.driver.TmshDriver as JavaTmshDriver
import io.github.bitwisecook.bigip.driver.TmuiDriver as JavaTmuiDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.secret.SecretToken

/**
 * A driver of the adaptor. A [ConnectedDriver] uses a [Connection]. A [CachedDriver] and a [DriverList]
 * use other drivers. Give one driver, or a list of drivers in order, for
 * each authority to [io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor.open]. A driver is the list
 * of itself, so a map can hold a driver or a list.
 */
sealed class Driver : Iterable<Driver> {
    internal abstract val java: JavaDriver

    override fun iterator(): Iterator<Driver> = listOf(this).iterator()
}

/** A driver over a [Connection]. */
sealed class ConnectedDriver : Driver() {
    /** The connection of the driver. */
    abstract val connection: Connection

    /**
     * The name of the driver, or null for the name of the type, such as `rest`. A device cannot have two
     * drivers with one name. The name is the source of each fact, and the journal keeps it for a recovery.
     */
    abstract val name: String?
}

/** The iControl REST driver, for reads and writes, with the [tmui] driver of the same device as an option. */
class RestDriver(
    override val connection: Connection,
    val tmui: TmuiDriver? = null,
    override val name: String? = null,
) : ConnectedDriver() {
    override val java: JavaRestDriver = JavaRestDriver(connection.java).let { rest ->
        val withTmui = tmui?.let { rest.withTmui(it.java) } ?: rest
        name?.let(withTmui::withName) ?: withTmui
    }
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
) : ConnectedDriver() {
    override val java: JavaTmshDriver = JavaTmshDriver(connection.java).let { tmsh ->
        val withTmui = tmui?.let { tmsh.withTmui(it.java) } ?: tmsh
        val withAsm = asm?.let { withTmui.withAsm(it.java) } ?: withTmui
        val withShell = shell?.let { withAsm.withShell(it.java) } ?: withAsm
        name?.let(withShell::withName) ?: withShell
    }
}

/** The tmctl statistics driver over a shell connection. Pair it with a REST or tmsh driver. */
class TmctlDriver(override val connection: Connection, override val name: String? = null) : ConnectedDriver() {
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
) : ConnectedDriver() {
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

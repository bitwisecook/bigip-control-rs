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
 * A driver of the adaptor over a [Connection]. Give one driver, or a list of drivers in order, for
 * each authority to [io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor.open]. A driver is the list
 * of itself, so a map can hold a driver or a list.
 */
sealed class Driver : Iterable<Driver> {
    /** The connection of the driver. */
    abstract val connection: Connection

    internal abstract val java: JavaDriver

    override fun iterator(): Iterator<Driver> = listOf(this).iterator()
}

/** The iControl REST driver, for reads and writes, with the [tmui] driver of the same device as an option. */
class RestDriver(override val connection: Connection, val tmui: TmuiDriver? = null) : Driver() {
    override val java: JavaRestDriver = JavaRestDriver(connection.java).let { rest ->
        tmui?.let { rest.withTmui(it.java) } ?: rest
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
) : Driver() {
    override val java: JavaTmshDriver = JavaTmshDriver(connection.java).let { tmsh ->
        val withTmui = tmui?.let { tmsh.withTmui(it.java) } ?: tmsh
        val withAsm = asm?.let { withTmui.withAsm(it.java) } ?: withTmui
        shell?.let { withAsm.withShell(it.java) } ?: withAsm
    }
}

/** The tmctl statistics driver over a shell connection. Pair it with a REST or tmsh driver. */
class TmctlDriver(override val connection: Connection) : Driver() {
    override val java: JavaTmctlDriver = JavaTmctlDriver(connection.java)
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
) : Driver() {
    override val java: JavaArchiveDriver = JavaArchiveDriver(connection.java).let { archive ->
        val withFormat = format?.let(archive::withFormat) ?: archive
        passphrase?.let(withFormat::withPassphrase) ?: withFormat
    }
}

/** The tmui driver over an HTTPS connection, for the `tmui` option of a REST or tmsh driver. */
class TmuiDriver(val connection: Connection) {
    internal val java: JavaTmuiDriver = JavaTmuiDriver(connection.java)
}

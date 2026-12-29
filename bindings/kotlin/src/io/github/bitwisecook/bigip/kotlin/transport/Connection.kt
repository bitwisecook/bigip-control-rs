// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.transport

import io.github.bitwisecook.bigip.transport.AsyncExchange
import io.github.bitwisecook.bigip.transport.CaCertificates
import io.github.bitwisecook.bigip.transport.Connection as JavaConnection
import io.github.bitwisecook.bigip.transport.FixtureDevice
import io.github.bitwisecook.bigip.transport.RestRequest
import io.github.bitwisecook.bigip.transport.RestResponse
import java.nio.file.Path
import java.util.concurrent.CompletionStage
import java.util.concurrent.Executor
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.future.future

/** Runs a task on the thread that gives it: the start of a coroutine, which does no work of the program. */
private val Direct = Executor { it.run() }

/**
 * The transport to one authority. It holds no password: at each login it asks the credentials
 * function of the providers. Give it to a driver of [io.github.bitwisecook.bigip.kotlin.driver].
 */
class Connection private constructor(internal val java: JavaConnection) {
    /**
     * A copy for another account. A driver reads the roles of the account at the first qualify,
     * and refuses what they do not permit. HTTPS and SSH log in as it.
     */
    fun withAccount(account: String): Connection = Connection(java.withAccount(account))

    companion object {
        /**
         * HTTPS to a management authority, such as `bigip.example:443`, for one account. The
         * certificate of the device must come from a public certificate authority. Turn [verifyTls]
         * off only for a lab.
         */
        fun https(authority: String, account: String, verifyTls: Boolean = true): Connection =
            Connection(JavaConnection.https(authority, account, verifyTls))

        /**
         * HTTPS that trusts only your own certificate authorities, such as
         * `CaCertificates.ofFile(path)`. The first call fails with the code
         * `bigip.transport.certificate` if the certificate of the device is not from them, or has
         * another name.
         */
        fun https(authority: String, account: String, ca: CaCertificates): Connection =
            Connection(JavaConnection.https(authority, account, ca))

        /** SSH to an authority, for one account, with an OpenSSH known-hosts file. */
        fun ssh(authority: String, account: String, knownHosts: Path): Connection =
            Connection(JavaConnection.ssh(authority, account, knownHosts))

        /**
         * Selects tmsh over an authenticated Bash login on a native [ssh] connection.
         * Give the result to a tmsh driver. This call does no I/O. The first request
         * verifies the Bash login and refuses a tmsh-only account.
         */
        fun tmshOverBash(ssh: Connection): Connection = Connection(JavaConnection.tmshOverBash(ssh.java))

        /** The device shell and tmsh through the iControl REST driver of an HTTPS connection. */
        fun shellOverRest(https: Connection): Connection = Connection(JavaConnection.shellOverRest(https.java))

        /** The `/mgmt/tm/asm` routes through the device shell of a connection, for the `asm` option. */
        fun asmShell(shell: Connection): Connection = Connection(JavaConnection.asmShell(shell.java))

        /** A local file, such as a UCS or an SCF. It is read when a driver asks. */
        fun file(path: Path): Connection = Connection(JavaConnection.file(path))

        /** Bytes in memory, such as an archive, with a name for provenance. */
        fun bytes(name: String, content: ByteArray): Connection = Connection(JavaConnection.bytes(name, content))

        /** The fixture device, for tests: iControl REST and tmsh. */
        fun fixture(device: FixtureDevice): Connection = Connection(JavaConnection.fixture(device))

        /**
         * iControl REST through your exchange, which adds the credentials itself. Each call runs on
         * the dispatcher. [verifiesTls] says that the exchange verifies the certificate of the
         * appliance: the library sends a secret only through such an exchange.
         */
        fun exchange(
            mine: Exchange,
            verifiesTls: Boolean = false,
            dispatcher: CoroutineDispatcher = Dispatchers.IO,
        ): Connection {
            val scope = CoroutineScope(SupervisorJob() + dispatcher)
            return Connection(JavaConnection.asyncExchange(object : AsyncExchange {
                override fun send(request: RestRequest): CompletionStage<RestResponse> =
                    scope.future { mine.send(request) }

                override fun verifiesTls(): Boolean = verifiesTls
            }, Direct))
        }
    }
}

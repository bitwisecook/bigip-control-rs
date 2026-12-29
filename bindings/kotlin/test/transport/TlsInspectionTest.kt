// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.DeadlineException
import io.github.bitwisecook.bigip.errors.IntegrityException
import io.github.bitwisecook.bigip.errors.InvalidException
import io.github.bitwisecook.bigip.kotlin.adaptor.Providers
import io.github.bitwisecook.bigip.kotlin.driver.TcpEvidence
import io.github.bitwisecook.bigip.kotlin.driver.TmshDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.kotlin.transport.TlsHandshake
import io.github.bitwisecook.bigip.kotlin.transport.TlsHandshake.Sni
import io.github.bitwisecook.bigip.model.Endpoint
import io.github.bitwisecook.bigip.secret.SecretValue
import io.github.bitwisecook.bigip.transport.CaCertificates
import java.io.ByteArrayOutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.nio.file.Path
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

private fun invalid(work: () -> Unit) {
    try {
        work()
        error("Expected an invalid inspection operation")
    } catch (_: InvalidException) {
    }
}

private fun InetSocketAddress.tupleAddress() = Endpoint.parse("${address.hostAddress}%0:$port")

fun main(args: Array<String>) = runBlocking {
    check(System.getenv("PATH").isEmpty())
    val endpoint = InetSocketAddress(InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1)), args[0].substringAfter(':').toInt())
    val roots = CaCertificates.ofPem(args[1])
    val trustFile = CaCertificates.ofFile(Path.of(args[4]))
    val wrongRoots = CaCertificates.ofPem(args[2])
    val driver = TmshDriver(Connection.shellOverRest(Connection.https(args[3], "reader", trustFile)))
    val providers = Providers.journal(Path.of("/dev/null/unused-read-journal")).credentials { _, _ ->
        SecretValue.of("fixture")
    }
    val identity = TcpEvidence.Identity("baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3")
    val retired = mutableListOf<TlsHandshake.Connection>()
    val timeout = 4.seconds
    val result = TlsHandshake.inspect(endpoint, "localhost", Sni.NAMED, roots, timeout) { socket ->
        retired += socket
        check(socket.peer == endpoint && socket.local.port != 0)
        val nested = TlsHandshake.inspectBlocking(endpoint, "localhost", Sni.OMIT, trustFile, timeout) { child ->
            retired += child
            invalid { socket.remaining() }
            check(child.observation.leafDer.contentEquals(socket.observation.leafDer))
            check(child.local.port != socket.local.port)
            child.local
        }
        check(nested.value == retired.last().local)
        invalid { retired.last().remaining() }
        invalid { socket.read(0) }
        invalid { socket.write(ByteArray(65537)) }

        val request = "HEAD /inspect HTTP/1.1\r\nHost: localhost\r\n\r\n".encodeToByteArray()
        var sent = 0
        while (sent < request.size) {
            val count = socket.write(request.copyOfRange(sent, request.size))
            check(count > 0)
            sent += count
        }
        socket.flush()
        val reply = ByteArrayOutputStream()
        while ("\r\n\r\n" !in reply.toString(Charsets.US_ASCII)) {
            val chunk = socket.read(4096 - reply.size())
            check(chunk.isNotEmpty())
            reply.writeBytes(chunk)
        }
        check(reply.toString(Charsets.US_ASCII).startsWith("HTTP/1.1 204 "))

        val query = TcpEvidence.Tuple(socket.local.tupleAddress(), socket.peer.tupleAddress())
        val budget = socket.remaining()
        val proof = runBlocking {
            withTimeout(budget) { driver.tcpConnection(query, identity, budget, providers = providers) }
        }
        check(proof.query == query && proof.device == identity)
        check((proof.match as TcpEvidence.Match.Unique).origin == Endpoint.parse("198.51.100.20:8443"))
        proof
    }
    check(result.observation.leafDer.contentEquals(retired.first().observation.leafDer))
    check(result.value.match is TcpEvidence.Match.Unique)
    retired.forEach { invalid { it.remaining() } }

    for (badName in listOf(true, false)) {
        try {
            TlsHandshake.inspect<Unit>(
                endpoint, if (badName) "wrong.example" else "localhost", if (badName) Sni.NAMED else Sni.OMIT,
                if (badName) roots else wrongRoots, timeout,
            ) { error("Trust failure must skip inspection") }
            error("Expected a trust failure")
        } catch (expected: IntegrityException) {
            check(expected.code() == "bigip.transport.certificate")
        }
    }
    val refusal = IllegalStateException("Application refused the connection")
    try {
        TlsHandshake.inspect<Unit>(endpoint, "localhost", Sni.OMIT, roots, timeout) {
            retired += it
            throw refusal
        }
        error("Expected application failure")
    } catch (expected: IllegalStateException) {
        check(expected === refusal)
    }
    invalid { retired.last().remaining() }
    try {
        TlsHandshake.inspect(endpoint, "localhost", Sni.NAMED, roots, 500.milliseconds) {
            retired += it
            Thread.sleep(650)
        }
        error("A late result must be withheld")
    } catch (expected: DeadlineException) {
        check(expected.code() == "bigip.tls.inspection-deadline")
    }
    invalid { retired.last().remaining() }

    var stoppedBeforeConnecting = false
    launch(start = CoroutineStart.UNDISPATCHED) {
        cancel()
        try {
            TlsHandshake.inspect(endpoint, "localhost", Sni.NAMED, roots, timeout) {
                error("A pre-cancelled task must be refused")
            }
        } catch (_: CancellationException) {
            stoppedBeforeConnecting = true
        }
    }.join()
    check(stoppedBeforeConnecting)
    println("TLS inspection verified")
}

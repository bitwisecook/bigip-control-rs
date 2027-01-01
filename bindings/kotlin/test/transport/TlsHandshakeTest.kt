// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.errors.DeadlineException
import io.github.bitwisecook.bigip.errors.IntegrityException
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.transport.TlsHandshake
import io.github.bitwisecook.bigip.kotlin.transport.TlsHandshake.Sni
import io.github.bitwisecook.bigip.transport.CaCertificates
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.nio.file.Files
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext

private val deadline = 3.seconds

private inline fun <reified E : Exception> expect(code: String? = null, probe: () -> Unit) {
    try {
        probe()
        error("Expected ${E::class.simpleName}")
    } catch (failure: Exception) {
        if (failure !is E || (code != null && (failure as BigipException).code != code)) throw failure
    }
}

fun main(args: Array<String>) = runBlocking {
    check(args.size == 3 && System.getenv("PATH") == "")
    val loopback = InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1))
    val endpoint = InetSocketAddress(loopback, args[0].substringAfterLast(':').toInt())
    val roots = CaCertificates.ofPem(args[1])
    val unrelated = CaCertificates.ofPem(args[2])
    val before = Clock.System.now()
    val named = TlsHandshake.probe(endpoint, "localhost", Sni.NAMED, roots, deadline)
    val rootFile = Files.createTempFile("bigip-kotlin-probe-ca-", ".pem")
    val fallback = try {
        Files.writeString(rootFile, args[1])
        TlsHandshake.probe(endpoint, "localhost", Sni.OMIT, CaCertificates.ofFile(rootFile), deadline)
    } finally {
        Files.delete(rootFile)
    }

    check(named.sni == Sni.NAMED && fallback.sni == Sni.OMIT)
    for (observation in listOf(named, fallback)) {
        check(observation.endpoint == endpoint && observation.verificationName == "localhost")
        check(observation.startedAt in before..Clock.System.now())
    }
    check(named.trustRootsSha256.size == 32 && named.leafDer.isNotEmpty())
    named.leafDer.fill(0)
    named.trustRootsSha256.fill(0)
    check(named.leafDer.contentEquals(fallback.leafDer))
    check(named.trustRootsSha256.contentEquals(fallback.trustRootsSha256))

    expect<IntegrityException>("bigip.transport.certificate") {
        TlsHandshake.probe(endpoint, "wrong.example", Sni.OMIT, roots, deadline)
    }
    expect<IntegrityException>("bigip.transport.certificate") {
        TlsHandshake.probe(endpoint, "localhost", Sni.OMIT, unrelated, deadline)
    }
    expect<IllegalArgumentException> {
        TlsHandshake.probe(endpoint, "localhost", Sni.NAMED, roots, Duration.INFINITE)
    }
    expect<IllegalArgumentException> {
        TlsHandshake.probe(endpoint, "localhost", Sni.NAMED, roots, Duration.ZERO)
    }
    ServerSocket(0, 1, loopback).use { stalled ->
        expect<DeadlineException>("bigip.tls.probe-timeout") {
            TlsHandshake.probe(stalled.localSocketAddress as InetSocketAddress, "localhost", Sni.NAMED,
                roots, 100.milliseconds)
        }
    }

    var observedCancellation = false
    launch {
        cancel()
        expect<CancellationException> {
            TlsHandshake.probe(endpoint, "localhost", Sni.NAMED, roots, deadline)
        }
        observedCancellation = true
    }.join()
    check(observedCancellation)

    // The blocking native call runs even if the caller is already on the I/O dispatcher.
    // Once the listener accepts the connection, cancel without releasing the TLS stall.
    ServerSocket(0, 1, loopback).use { stalled ->
        stalled.soTimeout = 2_000
        var inFlightCancelled = false
        val inFlight = launch(Dispatchers.IO) {
            expect<CancellationException> {
                TlsHandshake.probe(stalled.localSocketAddress as InetSocketAddress, "localhost", Sni.NAMED,
                    roots, 1.seconds)
            }
            inFlightCancelled = true
        }
        withContext(Dispatchers.IO) {
            stalled.accept().use { inFlight.cancelAndJoin() }
        }
        check(inFlightCancelled)
    }

    System.out.write(named.trustRootsSha256)
    System.out.write(named.leafDer)
}

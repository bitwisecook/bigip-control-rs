// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.transport

import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.transport.CaCertificates
import io.github.bitwisecook.bigip.transport.TlsHandshake as JavaTlsHandshake
import java.io.IOException
import java.net.InetSocketAddress
import kotlin.time.Duration
import kotlin.time.Instant
import kotlin.time.toKotlinDuration
import kotlin.time.toJavaDuration
import kotlin.time.toKotlinInstant
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** Collects verified TLS evidence directly from a serving listener. */
object TlsHandshake {
    /** Controls whether the verification name is also sent in the SNI extension. */
    enum class Sni {
        /** Send the verification name as SNI. */
        NAMED,

        /** Exercise the default selection without sending SNI. */
        OMIT,
    }

    /**
     * Evidence from one fresh TLS connection, with independently owned certificate bytes.
     *
     * @property endpoint the listener reached by the probe
     * @property verificationName the DNS name verified against the certificate in either SNI mode
     * @property sni the SNI mode used by the handshake
     * @property startedAt the time when the probe started connecting
     */
    class Observation internal constructor(
        val endpoint: InetSocketAddress,
        val verificationName: String,
        val sni: Sni,
        val startedAt: Instant,
        private val roots: ByteArray,
        private val leaf: ByteArray,
    ) {
        /** A copy of the 32-byte fingerprint of the trusted CA root set. */
        val trustRootsSha256: ByteArray get() = roots.copyOf()

        /** A copy of the DER-encoded certificate served by the listener. */
        val leafDer: ByteArray get() = leaf.copyOf()
    }

    /**
     * Verified evidence and the callback result, retained after closure.
     *
     * @property observation evidence from the inspected connection
     * @property value the callback result
     */
    data class Inspection<out T>(val observation: Observation, val value: T)

    /** Borrowed socket. I/O is valid only on the inspector's thread during the callback. */
    class Connection internal constructor(
        private val native: JavaTlsHandshake.Connection,
        sni: Sni,
    ) {
        /** Independently owned handshake evidence from this connection. */
        val observation: Observation = native.observation().toObservation(sni)

        /** The actual local socket address, including any IPv6 scope. */
        val local: InetSocketAddress get() = native.local()

        /** The actual peer socket address, including any IPv6 scope. */
        val peer: InetSocketAddress get() = native.peer()

        /** Positive budget for external work, rounded down to whole milliseconds. */
        fun remaining(): Duration = native.remaining().toKotlinDuration()

        /** Reads once, up to 1 through 65536 bytes. An empty array indicates end of stream. */
        fun read(capacity: Int): ByteArray = native.read(capacity)

        /** Writes 1 through 65536 bytes once. Returns the accepted count, which may be short. */
        fun write(bytes: ByteArray): Int = native.write(bytes)

        /** Flushes pending TLS output within the original deadline. */
        fun flush() = native.flush()
    }

    /**
     * Inspects an open verified connection on the I/O dispatcher. The synchronous [inspector]
     * runs on one thread and owns no socket. Bound external work using [Connection.remaining].
     * Cancellation before dispatch prevents the connection. In-flight synchronous application
     * code must return before closure. A cancelled coroutine does not receive an observation.
     *
     * @see inspectBlocking
     */
    suspend fun <T> inspect(
        endpoint: InetSocketAddress,
        verificationName: String,
        sni: Sni,
        trustRoots: CaCertificates,
        timeout: Duration,
        inspector: (Connection) -> T,
    ): Inspection<T> = withContext(Dispatchers.IO) {
        // Transport the original Throwable as a value across the dispatcher.
        // Coroutine stack-trace recovery may otherwise copy the callback's exception.
        val result = runCatching { inspectBlocking(endpoint, verificationName, sni, trustRoots, timeout, inspector) }
        ensureActive()
        result
    }.getOrThrow()

    /**
     * Verifies TLS and inspects the open socket on the calling thread. The socket closes before
     * returning or throwing. Bound any external work to the remaining deadline. Establish
     * physical member attribution for shared addresses separately.
     *
     * @param endpoint resolved socket address with a nonzero port
     * @param verificationName DNS name to verify against the served certificate
     * @param sni whether to include that name in the SNI extension
     * @param trustRoots trusted PEM certificates
     * @param timeout positive finite handshake and inspection deadline
     * @param inspector callback receiving the borrowed socket after trust verification
     * @return the verified observation and accepted result
     * @throws BigipException if the native handshake or inspection fails
     * @throws IOException if a local trust-root file cannot be read
     */
    fun <T> inspectBlocking(
        endpoint: InetSocketAddress,
        verificationName: String,
        sni: Sni,
        trustRoots: CaCertificates,
        timeout: Duration,
        inspector: (Connection) -> T,
    ): Inspection<T> {
        require(timeout.isFinite() && timeout.isPositive()) { "The inspection timeout must be positive and finite" }
        val result = JavaTlsHandshake.inspect<T, Throwable>(
            endpoint, verificationName, sni.toJava(), trustRoots, timeout.toJavaDuration(),
        ) { inspector(Connection(it, sni)) }
        return Inspection(result.observation().toObservation(sni), result.value())
    }

    /**
     * Opens a fresh TLS connection on the I/O dispatcher. Verifies the chain and DNS name
     * against the explicit trust roots in either SNI mode. Sends no application data.
     * Physical member attribution for a shared endpoint requires separate evidence.
     *
     * Cancellation before dispatch prevents the connection. Once started, the native call can
     * finish by its own deadline. A cancelled coroutine does not receive the observation.
     *
     * @param endpoint resolved socket address with a nonzero port
     * @param verificationName DNS name to verify against the served certificate
     * @param sni whether to include that name in the SNI extension
     * @param trustRoots trusted PEM certificates
     * @param timeout positive finite connection and handshake deadline, rounded up to milliseconds
     * @return the verified observation
     * @throws IllegalArgumentException if the endpoint or timeout is invalid
     * @throws IOException if a local trust-root file cannot be read
     * @throws BigipException if the native probe cannot verify the handshake
     */
    suspend fun probe(
        endpoint: InetSocketAddress,
        verificationName: String,
        sni: Sni,
        trustRoots: CaCertificates,
        timeout: Duration,
    ): Observation = withContext(Dispatchers.IO) {
        require(timeout.isFinite() && timeout.isPositive()) { "The probe timeout must be positive and finite" }
        try {
            JavaTlsHandshake.probe(endpoint, verificationName, sni.toJava(), trustRoots, timeout.toJavaDuration())
                .toObservation(sni)
        } finally {
            ensureActive()
        }
    }

    private fun Sni.toJava(): JavaTlsHandshake.Sni = when (this) {
        Sni.NAMED -> JavaTlsHandshake.Sni.NAMED
        Sni.OMIT -> JavaTlsHandshake.Sni.OMIT
    }

    private fun JavaTlsHandshake.Observation.toObservation(sni: Sni): Observation = Observation(
        endpoint(),
        verificationName(),
        sni,
        startedAt().toKotlinInstant(),
        trustRootsSha256(),
        leafDer(),
    )
}

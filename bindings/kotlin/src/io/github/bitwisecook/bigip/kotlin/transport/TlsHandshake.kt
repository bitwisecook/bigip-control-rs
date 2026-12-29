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
        val mode = when (sni) {
            Sni.NAMED -> JavaTlsHandshake.Sni.NAMED
            Sni.OMIT -> JavaTlsHandshake.Sni.OMIT
        }
        val observed = try {
            JavaTlsHandshake.probe(endpoint, verificationName, mode, trustRoots, timeout.toJavaDuration())
        } finally {
            ensureActive()
        }
        Observation(
            observed.endpoint(),
            observed.verificationName(),
            sni,
            observed.startedAt().toKotlinInstant(),
            observed.trustRootsSha256(),
            observed.leafDer(),
        )
    }
}

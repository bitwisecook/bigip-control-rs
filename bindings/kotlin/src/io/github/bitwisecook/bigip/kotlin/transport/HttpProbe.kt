// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.transport

import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.transport.CaCertificates
import io.github.bitwisecook.bigip.transport.HttpProbe as JavaHttpProbe
import java.io.IOException
import java.net.InetSocketAddress
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlin.time.toJavaDuration
import kotlin.time.toKotlinDuration
import kotlin.time.toKotlinInstant
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** Collects exact-protocol application HTTP evidence from a pinned native socket. */
object HttpProbe {
    /** Exact HTTP version to use. */
    enum class Protocol { HTTP_1_0, HTTP_1_1, HTTP_2, HTTP_3 }

    /** Methods permitted for collecting response headers. */
    enum class Method { HEAD, GET }

    /** Trust policy applied to the response socket. */
    sealed interface Trust

    /** Explicit cleartext HTTP. */
    data object Plain : Trust

    /**
     * TLS verification for the request authority.
     *
     * @property roots exclusive CA roots, or null to use the public Web PKI bundle
     * @param leafSha256 optional exact 32-byte digest of the DER leaf
     */
    class Tls(val roots: CaCertificates? = null, leafSha256: ByteArray? = null) : Trust {
        private val leaf = leafSha256?.copyOf()?.also {
            require(it.size == 32) { "Expected 32 HTTP probe fingerprint bytes" }
        }

        /** An owned copy of the exact leaf pin, if present. */
        val leafSha256: ByteArray? get() = leaf?.copyOf()
    }

    /** One request from an operator-approved vantage. */
    data class Request(
        val endpoint: InetSocketAddress,
        val vantage: String,
        val scopeRevision: String,
        val authority: String,
        val resource: String = "/",
        val httpHost: String? = null,
        val protocol: Protocol = Protocol.HTTP_1_1,
        val method: Method = Method.HEAD,
        val trust: Trust = Tls(),
        val timeout: Duration = 5.seconds,
    )

    /** TLS trust verified on the socket that served this response. */
    class VerifiedTrust internal constructor(private val native: JavaHttpProbe.VerifiedTrust) {
        /** The verified authority name or IP. */
        val name: String get() = native.name()

        /** An owned copy of the exact DER leaf fingerprint. */
        val leafSha256: ByteArray get() = native.leafSha256()

        /** An owned copy of the explicit root-set fingerprint, if supplied. */
        val rootsSha256: ByteArray? get() = native.rootsSha256()
    }

    /** One retained header pair. Repeated headers are separate records. */
    data class Header(val name: String, val value: String)

    /** Independently owned evidence from a single application response. */
    class Evidence internal constructor(native: JavaHttpProbe.Evidence) {
        val endpoint: InetSocketAddress = native.endpoint()
        val vantage: String = native.vantage()
        val scopeRevision: String = native.scopeRevision()
        val authority: String = native.authority()
        val resource: String = native.resource()
        val httpHost: String? = native.httpHost()
        val peer: InetSocketAddress = native.peer()
        val local: InetSocketAddress? = native.local()
        val startedAt: Instant = native.startedAt().toKotlinInstant()
        val headersElapsed: Duration = native.headersElapsed().toKotlinDuration()
        val requestedProtocol: Protocol = Protocol.valueOf(native.requestedProtocol().name)
        val observedProtocol: Protocol = Protocol.valueOf(native.observedProtocol().name)
        val method: Method = Method.valueOf(native.method().name)
        val verified: VerifiedTrust? = native.verified()?.let(::VerifiedTrust)
        val status: Int = native.status()
        val headers: List<Header> = java.util.List.copyOf(native.headers().map { Header(it.name(), it.value()) })
    }

    /**
     * Run the probe on the I/O dispatcher. Cancellation before dispatch prevents the connection.
     * An already dispatched probe retains its original deadline and a cancelled coroutine
     * receives no evidence.
     *
     * @throws BigipException if the native probe cannot produce evidence
     * @throws IOException if a local root file cannot be read
     */
    suspend fun observe(request: Request): Evidence = withContext(Dispatchers.IO) {
        ensureActive()
        val result = runCatching { observeBlocking(request) }
        ensureActive()
        result
    }.getOrThrow()

    /**
     * Collect one response in process on the calling thread. The probe does not redirect,
     * retry, change protocol or collect the response body.
     *
     * @throws BigipException if the native probe cannot produce evidence
     * @throws IOException if a local root file cannot be read
     */
    fun observeBlocking(request: Request): Evidence {
        require(request.timeout.isFinite() && request.timeout.isPositive()) {
            "The HTTP probe timeout must be positive and finite"
        }
        val trust = when (val policy = request.trust) {
            Plain -> JavaHttpProbe.Plain()
            is Tls -> JavaHttpProbe.Tls(policy.roots, policy.leafSha256)
        }
        return Evidence(JavaHttpProbe.observe(JavaHttpProbe.Request(
            request.endpoint, request.vantage, request.scopeRevision, request.authority, request.resource,
            request.httpHost, JavaHttpProbe.Protocol.valueOf(request.protocol.name),
            JavaHttpProbe.Method.valueOf(request.method.name), trust, request.timeout.toJavaDuration(),
        )))
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.transport.HttpProbe
import io.github.bitwisecook.bigip.transport.CaCertificates
import java.net.InetAddress
import java.net.InetSocketAddress
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

fun main(args: Array<String>) = runBlocking {
    check(System.getenv("PATH") == "")
    val endpoint = InetSocketAddress(InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1)),
        args[0].substringAfterLast(':').toInt())
    val roots = CaCertificates.ofPem(args[1])
    val request = HttpProbe.Request(endpoint, "fixture", "scope-v1", "localhost",
        resource = "/health?view=short", httpHost = "service.test", trust = HttpProbe.Tls(roots), timeout = 3.seconds)

    val queued = launch(start = CoroutineStart.LAZY) { HttpProbe.observe(request) }
    queued.cancel()
    queued.join()
    check(queued.isCancelled)

    val evidence = HttpProbe.observe(request)
    check(evidence.endpoint == endpoint && evidence.peer == endpoint)
    check(evidence.vantage == "fixture" && evidence.scopeRevision == "scope-v1")
    check(evidence.authority == "localhost" && evidence.httpHost == "service.test")
    check(evidence.resource == "/health?view=short" && evidence.local != null)
    check(evidence.method == HttpProbe.Method.HEAD && evidence.status == 302)
    check(evidence.requestedProtocol == HttpProbe.Protocol.HTTP_1_1)
    check(evidence.observedProtocol == HttpProbe.Protocol.HTTP_1_1)
    check(evidence.headersElapsed > Duration.ZERO)
    check(HttpProbe.Header("server-timing", "backend;dur=2") in evidence.headers)
    check(evidence.headers.none { it.name == "location" || it.name == "set-cookie" })
    val verified = checkNotNull(evidence.verified)
    check(verified.name == "localhost")
    check(verified.leafSha256.size == 32 && verified.rootsSha256?.size == 32)

    suspend fun refuses(request: HttpProbe.Request, code: String) {
        try {
            HttpProbe.observe(request)
            error("Invalid probe returned evidence")
        } catch (error: BigipException) {
            check(error.code() == code) { error.code() }
        }
    }

    val wrong = verified.leafSha256
    wrong[0] = (wrong[0].toInt() xor 1).toByte()
    val wrongTrust = HttpProbe.Tls(roots, wrong)
    wrong[0] = (wrong[0].toInt() xor 1).toByte()
    refuses(request.copy(trust = wrongTrust), "bigip.http.probe-leaf")
    refuses(request.copy(authority = "other.test"), "bigip.http.probe-tls")
    refuses(request.copy(resource = "//other.test"), "bigip.http.probe-argument")
    System.out.write(verified.leafSha256)
    System.out.write(checkNotNull(verified.rootsSha256))
}

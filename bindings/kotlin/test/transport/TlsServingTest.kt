// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.adaptor.TlsRollout
import io.github.bitwisecook.bigip.kotlin.transport.TlsHandshake
import io.github.bitwisecook.bigip.transport.CaCertificates
import java.net.InetSocketAddress
import java.net.URI
import java.time.Instant
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

fun main(args: Array<String>) = runBlocking {
    check(args.size == 3 && System.getenv("PATH") == "")
    val uri = URI.create("https://" + args[0])
    val endpoint = InetSocketAddress(uri.host, uri.port)
    val roots = CaCertificates.ofPem(args[1])
    val otherRoots = CaCertificates.ofPem(args[2])
    val trust = TlsRollout.servingTrustRevision(roots)
    val scope = "1".repeat(64)
    val selector = "2".repeat(64)
    val named = TlsRollout.Path("lab2", "/Common/shop", TlsRollout.Selector.IRule("/Common/choose"), "localhost")
    val fallback = TlsRollout.Path("lab2", "/Common/shop", TlsRollout.Selector.DefaultProfile)
    val required = listOf(named, fallback).map { TlsRollout.Required(it, selector, "localhost", trust) }
    val start = Instant.now().epochSecond.toULong()
    val request = TlsRollout.Request("order-1", scope, TlsRollout.Leaf("2", "0".repeat(64)),
        start, start + 60UL, 60UL, required)
    fun verify(request: TlsRollout.Request, proofs: List<TlsRollout.Handshake>): TlsRollout.Verification {
        val now = Instant.now().epochSecond.toULong()
        val inventory = TlsRollout.Inventory(scope, true, required.map {
            TlsRollout.Configured(it.path, now, selector, request.expectedLeaf)
        })
        return TlsRollout.verify(request, inventory, proofs, now)
    }

    val cancelled = launch(start = CoroutineStart.LAZY) {
        TlsRollout.observeServing(request, named, endpoint, roots, 3.seconds) { error("cancelled callback ran") }
    }
    cancelled.cancelAndJoin()
    var retained: TlsHandshake.Connection? = null
    val attribute: (TlsHandshake.Connection) -> TlsRollout.Attribution = { live ->
        check(live.peer == endpoint && live.local.port != live.peer.port && live.remaining().isPositive())
        retained = live
        TlsRollout.Attribution(named.member, selector)
    }
    val first = TlsRollout.observeServing(request, named, endpoint, roots, 3.seconds, attribute)
    check(checkNotNull(retained).observation.sni == TlsHandshake.Sni.NAMED)
    val second = TlsRollout.observeServingBlocking(request, fallback, endpoint, roots, 3.seconds, attribute)
    check(checkNotNull(retained).observation.sni == TlsHandshake.Sni.OMIT)
    check(first.path == named && second.path == fallback && first.freshHandshake && first.chainVerified)
    check(first.verifiedName == "localhost" && first.trustRevision == trust)
    val leaf = checkNotNull(first.leaf)
    check(leaf.serial == "2")
    check(verify(request, listOf(first, second)).selections.all { it.status == TlsRollout.Status.WRONG_SERVED_LEAF })
    val approved = request.copy(expectedLeaf = leaf)
    check(verify(approved, listOf(first, second)).complete)
    val closed = runCatching { checkNotNull(retained).remaining() }.exceptionOrNull()
    check(closed is BigipException && closed.code() == "bigip.c.argument")

    val unknown = TlsRollout.observeServing(request, named, endpoint, roots, 3.seconds) { TlsRollout.Attribution() }
    check(unknown.servingMember == null && unknown.selectorDigest == null)
    check(verify(approved, listOf(unknown, second)).selections.first().status == TlsRollout.Status.UNVERIFIED_MEMBER)

    val refused = IllegalStateException("attribution refused")
    val failure = runCatching {
        TlsRollout.observeServing(request, fallback, endpoint, roots, 3.seconds) { throw refused }
    }.exceptionOrNull()
    check(failure === refused)
    val untrusted = runCatching {
        TlsRollout.observeServing(request, fallback, endpoint, otherRoots, 3.seconds) { error("untrusted callback ran") }
    }.exceptionOrNull()
    check(untrusted is BigipException && untrusted.code() == "bigip.transport.certificate")
    val unscoped = runCatching {
        TlsRollout.observeServing(request, named.copy(member = "lab3"), endpoint, roots, 3.seconds) {
            error("unscoped callback ran")
        }
    }.exceptionOrNull()
    check(unscoped is BigipException && unscoped.code() == "bigip.c.argument")
    println(trust)
    println(leaf.sha256)
}

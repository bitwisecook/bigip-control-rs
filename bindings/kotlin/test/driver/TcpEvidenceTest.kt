// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.InvalidException
import io.github.bitwisecook.bigip.errors.StaleException
import io.github.bitwisecook.bigip.kotlin.adaptor.Providers
import io.github.bitwisecook.bigip.kotlin.driver.TcpEvidence
import io.github.bitwisecook.bigip.kotlin.driver.TmshDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.Endpoint
import io.github.bitwisecook.bigip.secret.SecretValue
import io.github.bitwisecook.bigip.transport.CaCertificates
import java.nio.file.Path
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

fun main(args: Array<String>) = runBlocking {
    check(System.getenv("PATH").isEmpty())
    val https = Connection.https(args[0], "reader", CaCertificates.ofFile(Path.of(args[1])))
    val driver = TmshDriver(Connection.shellOverRest(https))
    val providers = Providers.journal(Path.of("/dev/null/unused-read-journal")).credentials { _, account ->
        check(account == "reader")
        SecretValue.of("fixture")
    }
    val identity = TcpEvidence.Identity("baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3")
    val query = TcpEvidence.Tuple(Endpoint.parse("192.0.2.1%0:51000"), Endpoint.parse("192.0.2.2%0:443"))
    val owner = TcpEvidence.Owner("/Common/floating", "/Common/local", listOf("/Common/local", "/Common/peer"))
    val local = TcpEvidence.Scope.LocalListener("/Common/listener", "/Common/192.0.2.2")
    val floating = TcpEvidence.Scope.FloatingListener(local.virtualServer, local.virtualAddress, owner)
    suspend fun read(scope: TcpEvidence.Scope = TcpEvidence.Scope.Exact, tuple: TcpEvidence.Tuple = query) =
        driver.tcpConnection(tuple, identity, 5.seconds, scope, providers)

    check(read().match == TcpEvidence.Match.Absent)
    check(read(TcpEvidence.Scope.Owned(owner)).match == TcpEvidence.Match.Ambiguous(2))
    val sample = read(local)
    val selected = read(floating).match as TcpEvidence.Match.Unique
    check(selected.translatedSource == Endpoint.parse("198.51.100.10%0:62000"))
    try {
        read(local)
        error("The changed binding must withhold the sample")
    } catch (expected: StaleException) {
        check(expected.code() == "bigip.preview.incomplete-baseline")
    }
    try {
        read(TcpEvidence.Scope.Owned(owner.copy(members = listOf(owner.local, owner.local))))
        error("Duplicate members must be refused")
    } catch (_: InvalidException) {
    }
    try {
        read(tuple = query.copy(listener = Endpoint.parse("192.0.2.2:443")))
        error("Implicit route domains must be refused")
    } catch (_: IllegalArgumentException) {
    }
    var stoppedBeforeRead = false
    launch(start = CoroutineStart.UNDISPATCHED) {
        cancel()
        try {
            read()
            error("A pre-cancelled task must be refused")
        } catch (_: CancellationException) {
            stoppedBeforeRead = true
        }
    }.join()
    check(stoppedBeforeRead)

    check(sample.device == identity && sample.query == query && sample.observedAt.epochSecond > 0)
    val row = sample.match as TcpEvidence.Match.Unique
    check(row.clientSide.client == Endpoint.parse("192.0.2.1:51000"))
    check(row.translatedSource == null && row.origin == Endpoint.parse("198.51.100.20:8443"))
    println("TCP evidence verified")
}

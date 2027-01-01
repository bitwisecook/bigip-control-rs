// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.IntegrityException
import io.github.bitwisecook.bigip.kotlin.adaptor.Providers
import io.github.bitwisecook.bigip.kotlin.driver.TcpEvidence
import io.github.bitwisecook.bigip.kotlin.driver.TmshDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.kotlin.transport.TlsHandshake.Sni
import io.github.bitwisecook.bigip.model.Endpoint
import io.github.bitwisecook.bigip.secret.SecretValue
import io.github.bitwisecook.bigip.transport.CaCertificates
import java.net.InetAddress
import java.net.InetSocketAddress
import java.nio.file.Path
import java.security.MessageDigest
import java.util.HexFormat
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

fun main(args: Array<String>) = runBlocking {
    check(args.size == 6 && System.getenv("PATH").isEmpty())
    val (address, port) = args[0].split(':')
    val endpoint = InetSocketAddress(InetAddress.getByName(address), port.toInt())
    val roots = HexFormat.of().parseHex(args[2])
    val leaf = HexFormat.of().parseHex(args[3])
    val ca = args[1].encodeToByteArray()
    val https = Connection.https(args[4], "reader", CaCertificates.ofFile(Path.of(args[5])))
    val driver = TmshDriver(Connection.shellOverRest(https))
    val insecure = TmshDriver(Connection.shellOverRest(Connection.https(args[4], "reader", verifyTls = false)))
    val providers = Providers.journal(Path.of("/dev/null/unused-read-journal")).credentials { _, account ->
        check(account == "reader")
        SecretValue.of("fixture")
    }
    val member = TcpEvidence.Identity("baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3")
    val owner = TcpEvidence.Owner("/Common/floating", "/Common/local", listOf("/Common/local", "/Common/peer"))
    val local = TcpEvidence.Scope.LocalListener("/Common/listener", "/Common/addr")
    val floating = TcpEvidence.Scope.FloatingListener(local.virtualServer, local.virtualAddress, owner)
    fun probe(sni: Sni = Sni.NAMED, pin: ByteArray = leaf) =
        TcpEvidence.TlsProbe(endpoint, "localhost", sni, ca, 3.seconds, 7u, pin)
    suspend fun refuses(target: TmshDriver, pin: ByteArray = leaf, code: String) {
        try {
            target.observeTlsListener(probe(pin = pin), member, local, providers)
            error("Expected $code")
        } catch (failure: IntegrityException) {
            check(failure.code() == code)
        }
    }

    val named = driver.observeTlsListener(probe(), member, local, providers)
    val fallback = driver.observeTlsListener(probe(Sni.OMIT), member, floating, providers)
    refuses(driver, code = "bigip.connection.evidence")
    refuses(driver, pin = ByteArray(32), code = "bigip.tls.probe-evidence")
    refuses(insecure, code = "bigip.connection.carrier")
    var stoppedBeforeRead = false
    launch(start = CoroutineStart.UNDISPATCHED) {
        cancel()
        try {
            driver.observeTlsListener(probe(), member, local, providers)
            error("An already cancelled coroutine opened a connection")
        } catch (_: CancellationException) {
            stoppedBeforeRead = true
        }
    }.join()
    check(stoppedBeforeRead)

    check(named.handshake.sni == Sni.NAMED && fallback.handshake.sni == Sni.OMIT)
    for (observed in listOf(named, fallback)) {
        check(observed.peer == endpoint && observed.handshake.endpoint == endpoint)
        check(observed.handshake.verificationName == "localhost" && observed.handshake.trustRootsSha256.contentEquals(roots))
        check(MessageDigest.getInstance("SHA-256").digest(observed.handshake.leafDer).contentEquals(leaf))
        val sample = observed.sample
        check(sample.device == member)
        check(sample.query.client == Endpoint.parse("${observed.local.address.hostAddress}%7:${observed.local.port}"))
        check(sample.query.listener == Endpoint.parse("${observed.peer.address.hostAddress}%7:${observed.peer.port}"))
        val row = sample.match as TcpEvidence.Match.Unique
        check(row.translatedSource == null && row.origin == Endpoint.parse("198.51.100.20:8443"))
    }
    println("TLS listener attribution verified")
}

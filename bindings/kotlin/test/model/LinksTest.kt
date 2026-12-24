// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The links between the objects of a view, over fixtures/tls-path/backup.ucs. Run it with -ea and
// -Xcheck:jni, and give it the path of the archive.

import io.github.bitwisecook.bigip.adaptor.View
import io.github.bitwisecook.bigip.driver.ArchiveFormat
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.errors.NotFoundException
import io.github.bitwisecook.bigip.errors.NotLoadedException
import io.github.bitwisecook.bigip.errors.UnsupportedException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.Device
import io.github.bitwisecook.bigip.kotlin.driver.ArchiveDriver
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.errors.target
import io.github.bitwisecook.bigip.kotlin.model.*
import io.github.bitwisecook.bigip.kotlin.model.ltm.*
import io.github.bitwisecook.bigip.kotlin.model.sys.*
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.Endpoint
import io.github.bitwisecook.bigip.model.MonitorRule
import io.github.bitwisecook.bigip.model.Network
import io.github.bitwisecook.bigip.model.ValueOrText
import io.github.bitwisecook.bigip.model.ltm.Pool
import io.github.bitwisecook.bigip.model.ltm.PoolMember
import io.github.bitwisecook.bigip.model.ltm.ProfileClientSsl
import io.github.bitwisecook.bigip.model.ltm.Virtual
import io.github.bitwisecook.bigip.model.sys.FileSslCert
import io.github.bitwisecook.bigip.model.sys.FileSslKey
import java.nio.file.Path
import kotlin.time.Clock
import kotlinx.coroutines.runBlocking

fun check(condition: Boolean, message: () -> String = { "check failed" }) {
    if (!condition) throw AssertionError(message())
}

inline fun <reified T : Throwable> expect(block: () -> Unit): T {
    try {
        block()
    } catch (thrown: Throwable) {
        if (thrown is T) return thrown
        throw AssertionError("Expected ${T::class.simpleName}, got $thrown", thrown)
    }
    throw AssertionError("Expected ${T::class.simpleName}")
}

suspend fun <T> withArchive(path: Path, block: suspend (Device) -> T): T =
    Adaptor.open(mapOf("backup" to ArchiveDriver(Connection.file(path), ArchiveFormat.UCS)))
        .use { block(it.device("backup")) }

fun pairs(server: Virtual): List<Pair<FileSslCert, FileSslKey>> =
    server.profiles.ofType<ProfileClientSsl>()
        .flatMap { it.certKeyChain.values }
        .map { checkNotNull(it.cert) to checkNotNull(it.key) }

fun aVirtualServerLeadsToItsCertificateAndKey(view: View) {
    for ((name, serial, match) in
        listOf(Triple("/Shop/checkout", "4A0FC301", true), Triple("/Shop/mismatch", "9B21", false))) {
        val (certificate, key) = pairs(view.get<Virtual>(name)).single()
        check(certificate.serialNumber == serial) { "${certificate.serialNumber}" }
        check(certificate.matches(key) == match) { name }
        check(certificate.notAfter!! > Clock.System.now())
    }
}

fun aKeyWithAPassphraseIsAnError(view: View) {
    val (certificate, key) = pairs(view.get<Virtual>("/Shop/locked")).single()
    check(expect<BigipException> { certificate.matches(key) }.code == "bigip.view.not-readable")
}

fun aCertificateKnowsItsUsers(view: View) {
    val (certificate, _) = pairs(view.get<Virtual>("/Shop/checkout")).single()
    val users = certificate.usedBy.users
    check(users.isNotEmpty() && users.all { it.field == "cert" && it.owner is ProfileClientSsl }) { "$users" }
}

fun aPartKnowsItsObject(view: View) {
    val server = view.get<Virtual>("/Shop/checkout")
    check(view.all<Virtual>().size == 3 && server in view.all<Virtual>() && server.parent == null)
    val profile = server.profiles.ofType<ProfileClientSsl>().first()
    check(profile.certKeyChain.values.all { it.parent == profile && view.`object`(it.ref) == it })
    check(server.profilesEntries.size == server.profiles.size)
}

fun aMissingObjectIsNotFound(view: View) {
    val error = expect<NotFoundException> { view.get<Virtual>("/Shop/nothing") }
    check("/Shop/nothing" in error.target!!)
    check(view.find<Virtual>("/Shop/nothing") == null)
    check(view.all<Pool>().isEmpty() && view.find<Pool>("/Shop/web") == null)
    check(expect<BigipException> { view.all<PoolMember>() }.code == "bigip.view.part")
}

fun aFieldThatIsNotSetIsNull(view: View) {
    val server = view.get<Virtual>("/Shop/checkout")
    check(server.description == null && server.defaultPool == null && server.defaultPoolLink == null)
    check(server.destination?.portNumber == 443) { "${server.destination}" }
}

suspend fun aLinkShowsWhyItLeadsNowhere(device: Device) {
    val profiles = device.load(Virtual::class).get<Virtual>("/Shop/checkout").profiles
    check(profiles.isNotEmpty() && profiles.names.size == profiles.links.size)
    val link = profiles.links.first()
    check(!link.isLoaded && link.name.startsWith("/") && link.error is NotLoadedException) { "$link" }
    expect<NotLoadedException> { profiles.forEach { it.name } }
}

suspend fun anArchiveHasNoAccountAndNoIdentity(device: Device) {
    check(device.access() == null)
    expect<UnsupportedException> { device.identity() }
}

suspend fun anEditTakesTypedValues(device: Device) {
    val pool = ref<Pool>("/Shop/web")
    check(pool == ref<Pool>("/Shop/web") && pool.ref.kind() == "ltm/pool")
    check(MonitorRule.atLeast(1, pool, pool).minimum == 1 && MonitorRule.all(pool).minimum == null)
    device.transaction {
        edit(pool) {
            loadBalancingMode = ValueOrText.of(Pool.LoadBalancingMode.ROUND_ROBIN)
            serviceDownAction = Pool.ServiceDownAction.RESET
            members["web1:80"].ratio = 3
            members.remove("web2:80")
            clearDescription()
        }
        edit(ref<Virtual>("/Shop/checkout")) {
            defaultPool = pool
            destination = Endpoint.parse("/Shop/192.0.2.1:443")
            source = Network.parse("10.0.0.0/8")
        }
    }
}

fun main(args: Array<String>) = runBlocking {
    withArchive(Path.of(args.single())) { device ->
        val shop = device.load(
            Virtual::class,
            follow = listOf("profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"),
        )
        aVirtualServerLeadsToItsCertificateAndKey(shop)
        aKeyWithAPassphraseIsAnError(shop)
        aCertificateKnowsItsUsers(shop)
        aPartKnowsItsObject(shop)
        aMissingObjectIsNotFound(shop)
        aFieldThatIsNotSetIsNull(shop)
        aLinkShowsWhyItLeadsNowhere(device)
        anArchiveHasNoAccountAndNoIdentity(device)
        anEditTakesTypedValues(device)
    }
    println("kotlin links: ok")
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold a list, and words that the catalogue does not have. Run it with -ea and
// -Xcheck:jni, and give it the path of fixtures/lists.scf.

import io.github.bitwisecook.bigip.driver.ArchiveFormat
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.driver.ArchiveDriver
import io.github.bitwisecook.bigip.kotlin.model.*
import io.github.bitwisecook.bigip.kotlin.model.ltm.*
import io.github.bitwisecook.bigip.kotlin.model.sys.*
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.Network
import io.github.bitwisecook.bigip.model.ValueOrText
import io.github.bitwisecook.bigip.model.ltm.MonitorTcp
import io.github.bitwisecook.bigip.model.ltm.ProfileHttp
import io.github.bitwisecook.bigip.model.ltm.ProfileHttp2
import io.github.bitwisecook.bigip.model.ltm.ProfileHttp2.ActivationModes
import io.github.bitwisecook.bigip.model.sys.Sshd
import java.nio.file.Path
import kotlinx.coroutines.runBlocking

fun same(found: Any?, want: Any?) {
    if (found != want) throw AssertionError("$found is not $want")
}

fun main(args: Array<String>) = runBlocking {
    val driver = ArchiveDriver(Connection.file(Path.of(args[0])), ArchiveFormat.SCF)
    Adaptor.open(mapOf("backup" to driver)).use { adaptor ->
        val device = adaptor.device("backup")
        val profiles = device.load(ProfileHttp::class)
        same(profiles.get<ProfileHttp>("/Common/two-words").encryptCookies, listOf("session", "basket"))
        same(profiles.get<ProfileHttp>("/Common/one-word").encryptCookies, listOf("session"))
        same(profiles.get<ProfileHttp>("/Common/no-word").encryptCookies, emptyList<String>())

        val modes = device.load(ProfileHttp2::class).get<ProfileHttp2>("/Common/modes").activationModes
        same(modes, listOf(ValueOrText.of(ActivationModes.ALPN), ValueOrText.text("h3")))
        val allow = device.load(Sshd::class).all<Sshd>().single().allow
        same(allow?.map { it.toString() }, listOf("10.0.0.0/8", "192.0.2.5", "ALL"))
        same(allow?.first(), ValueOrText.of(Network.parse("10.0.0.0/8")))

        val own = device.load(MonitorTcp::class).get<MonitorTcp>("/Common/own-port").destination
        same(own?.port()?.asInt, 8080)
        same(own?.address()?.isEmpty, true)

        val tx = device.transaction()
        tx.edit(ref<ProfileHttp2>("/Common/modes")) {
            activationModes = listOf(ValueOrText.of(ActivationModes.NPN), ValueOrText.text("h3"))
        }
    }
    println("lists: ok")
}

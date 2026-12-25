// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold nested blocks. Run it with -ea and -Xcheck:jni, and give it the path of
// fixtures/blocks.scf.

import io.github.bitwisecook.bigip.driver.ArchiveFormat
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.driver.ArchiveDriver
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.model.*
import io.github.bitwisecook.bigip.kotlin.model.apm.*
import io.github.bitwisecook.bigip.kotlin.model.ltm.*
import io.github.bitwisecook.bigip.kotlin.model.net.*
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.apm.PolicyPolicyItem
import io.github.bitwisecook.bigip.model.ltm.ProfileHttp
import io.github.bitwisecook.bigip.model.net.DnsResolver
import io.github.bitwisecook.bigip.model.net.TunnelsTunnel
import java.nio.file.Path
import kotlinx.coroutines.runBlocking

fun same(found: Any?, want: Any?) {
    if (found != want) throw AssertionError("$found is not $want")
}

fun main(args: Array<String>) = runBlocking {
    val driver = ArchiveDriver(Connection.file(Path.of(args[0])), ArchiveFormat.SCF)
    Adaptor.open(mapOf("backup" to driver)).use { adaptor ->
        val view = adaptor.device("backup")
            .load(ProfileHttp::class, DnsResolver::class, TunnelsTunnel::class, PolicyPolicyItem::class)
        // The file leaves out the block, so each of its fields is unknown.
        val plain = view.get<ProfileHttp>("/Common/plain").explicitProxy!!
        same((runCatching { plain.enabled }.exceptionOrNull() as BigipException).code, "bigip.view.not-provided")
        val profile = view.get<ProfileHttp>("/Common/proxy")
        val proxy = profile.explicitProxy!!
        same(proxy.enabled, true)
        same(proxy.hostNames, listOf("proxy.example.com", "proxy.example.net"))
        val user = proxy.tunnelName!!.usedBy.users.single()
        same(user.field to user.owner, "explicit-proxy.tunnel-name" to profile)

        val zones = proxy.dnsResolver!!.forwardZones
        same(zones.keys.toList(), listOf("example.com", "example.net"))
        same(zones.getValue("example.com").nameservers.keys.toList(), listOf("192.0.2.53:53", "192.0.2.54:53"))

        val rules = view.get<PolicyPolicyItem>("/Common/start").rules
        same(rules.map { it.caption to it.nextItem?.name },
            listOf("Successful" to "/Common/allow", "fallback" to "/Common/deny"))
    }
    println("blocks: ok")
}

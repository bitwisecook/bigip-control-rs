// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.CertificateExpiryInventory.State
import io.github.bitwisecook.bigip.adaptor.LoadOptions
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.CertificateExpiry
import io.github.bitwisecook.bigip.kotlin.adaptor.certificateExpiry
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.kotlin.transport.Exchange
import io.github.bitwisecook.bigip.transport.RestResponse
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.runBlocking

fun main() = runBlocking {
    val kind = "sys/file/ssl-cert"
    val calls = AtomicInteger()
    val driver = RestDriver(Connection.exchange(Exchange { request ->
        check(request.target().substringBefore('?') == "/mgmt/tm/sys/file/ssl-cert")
        check(request.method() == "GET" && request.body().isEmpty())
        calls.incrementAndGet()
        RestResponse.of(200, emptyMap(), """
            {"items":[
                {"name":"epoch.crt","partition":"Common","fullPath":"/Common/epoch.crt","expirationDate":0},
                {"name":"missing.crt","partition":"Common","fullPath":"/Common/missing.crt"}
            ]}
        """.trimIndent().toByteArray())
    }))
    val view = Adaptor.open(mapOf("edge" to listOf(driver))).use { adaptor ->
        adaptor.device("edge").load(LoadOptions.kinds(kind).whole(true))
    }
    val before = calls.get()
    val inventory = view.certificateExpiry
    check(before > 0 && calls.get() == before)
    check(inventory.complete && inventory.authority == "edge" && inventory.refusal == null)
    check(inventory.readAt?.seconds()?.let { it > 0 } == true)
    val (first, second) = inventory.files
    check(first.key.name() == "/Common/epoch.crt")
    val time = (first.expiry as CertificateExpiry.Expires).at
    check(time.seconds() == 0L && time.nanoseconds() == 0)
    val unavailable = second.expiry as CertificateExpiry.Unavailable
    check(unavailable.state == State.MISSING && unavailable.unreadReason == null)
    println("Kotlin certificate expiry: ok")
}

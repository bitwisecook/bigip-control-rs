// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.kotlin.driver.InventoryRequest
import io.github.bitwisecook.bigip.kotlin.adaptor.InventoryQuery
import io.github.bitwisecook.bigip.kotlin.adaptor.ObjectClassification
import io.github.bitwisecook.bigip.kotlin.adaptor.objectClassification
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.kotlin.transport.Exchange
import io.github.bitwisecook.bigip.transport.RestResponse
import kotlinx.coroutines.runBlocking

fun main() = runBlocking {
    val kind = "security/log/profile"
    val driver = RestDriver(Connection.exchange(Exchange { request ->
        check(request.method() == "GET" && request.body().isEmpty())
        val body = when (request.target().substringBefore('?')) {
            "/mgmt/tm/sys/version" -> """
                {"entries":{"version":{"nestedStats":{"entries":{
                  "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}
            """.trimIndent()
            "/mgmt/tm/cm/device" -> """{"items":[{"selfDevice":true,"machineId":"lab"}]}"""
            "/mgmt/tm/security/log/profile" -> """
                {"kind":"tm:security:log:profile:profilecollectionstate","totalItems":3,"items":[
                    {"name":"system","partition":"Common","fullPath":"/Common/system","generation":18446744073709551615,"builtIn":"enabled"},
                    {"name":"user","partition":"Common","fullPath":"/Common/user","builtIn":"disabled"},
                    {"name":"unknown","partition":"Common","fullPath":"/Common/unknown"}
                ]}
            """.trimIndent()
            else -> error("Unexpected route ${request.target()}")
        }
        RestResponse.of(200, emptyMap(), body.toByteArray())
    }))
    val request = InventoryRequest("site", kind, "Common", listOf("built-in"), 4, 4)
    val scan = driver.inventorySnapshot(listOf(request)).use { snapshot ->
        snapshot.scan(InventoryQuery(kind, "Common", emptyList()))
    }
    val rows = scan.use { it.page(4).use { page -> page.rows } }
    check(rows.all { it.fields().isEmpty() })
    check(rows.associate { it.key().name() to it.objectClassification } == mapOf(
        "/Common/system" to ObjectClassification.System(ObjectClassification.Marker("built-in", "rest", ULong.MAX_VALUE)),
        "/Common/user" to ObjectClassification.User(ObjectClassification.Marker("built-in", "rest", null)),
        "/Common/unknown" to ObjectClassification.Unknown,
    ))
    println("Kotlin object classification: ok")
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.InvalidException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.secret.SecretToken
import io.github.bitwisecook.bigip.transport.RestResponse
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.runBlocking

fun main() {
    val reads = AtomicInteger()
    val connection = Connection.exchange({ request ->
        check(request.method() == "GET" && request.target() == "/mgmt/shared/declarative-onboarding/info")
        reads.incrementAndGet()
        RestResponse.of(200, emptyMap(),
            """{"version":"1.49.0","schemaCurrent":"1.49.0","schemaMinimum":"1.0.0"}""".encodeToByteArray())
    })
    val declaration = """{"class":"Device","schemaVersion":"1.9.0","async":true}"""
    val token = SecretToken.named("fixture-document").withVersion("v1")
    Adaptor.openDrivers(mapOf("edge" to RestDriver(connection))).use { adaptor ->
        runBlocking {
            val device = adaptor.device("edge")
            check(device.onboardingExtension().version() == "1.49.0")
            val refusal = runCatching { device.onboardingTask("../info") }.exceptionOrNull()
            check(refusal is InvalidException)
            device.onboardingDeployment(declaration, token, "reviewed-do").use { draft ->
                check(draft.requestId == "reviewed-do" && draft.run == null)
            }
        }
        check(reads.get() == 1)
    }
}

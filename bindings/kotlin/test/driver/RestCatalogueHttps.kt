// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.driver.RestMethod
import io.github.bitwisecook.bigip.kotlin.adaptor.Providers
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.secret.SecretValue
import io.github.bitwisecook.bigip.transport.CaCertificates
import java.nio.file.Path

suspend fun main() {
    val authority = "localhost:${System.getenv("BIGIP_REST_FIXTURE_PORT")}"
    val ca = CaCertificates.ofFile(Path.of(System.getenv("BIGIP_REST_FIXTURE_CA")))
    val driver = RestDriver(Connection.https(authority, "reader", ca))
    val providers = Providers.inMemory().credentials { _, _ -> SecretValue.of("fixture") }
    val input = System.`in`.bufferedReader(Charsets.UTF_8)
    val payload = byteArrayOf(' '.code.toByte(), 0, 0xff.toByte(), '\n'.code.toByte())

    while (true) {
        val fields = input.readLine()?.split('\t') ?: break
        val probe = fields[0]
        val method = RestMethod.valueOf(fields[1])
        val route = fields[2]
        val response = driver.inspect(
            method,
            route,
            parameters = fields.drop(3),
            query = mapOf("\$select" to "fullPath,generation", "name" to "a & b", "probe" to probe),
            providers = providers,
        )
        val head = method == RestMethod.HEAD
        val headers = response.headers().filter { it.name() == "x-fixture" }.map { it.text() }
        check(response.status() == if (head) 403 else 200) { "$method $route: unexpected status" }
        check(response.body().contentEquals(if (head) byteArrayOf() else payload)) {
            "$method $route: unexpected body"
        }
        check(headers == listOf("first", "second")) { "$method $route: unexpected headers" }
        println(probe)
    }
}

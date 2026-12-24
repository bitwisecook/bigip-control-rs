// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Value
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.errors.InDoubtException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.Outcome
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.errors.delivery
import io.github.bitwisecook.bigip.kotlin.errors.errorClass
import io.github.bitwisecook.bigip.kotlin.errors.retry
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.kotlin.transport.Exchange
import io.github.bitwisecook.bigip.transport.FixtureDevice
import io.github.bitwisecook.bigip.transport.RestRequest
import io.github.bitwisecook.bigip.transport.RestResponse
import java.io.IOException
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.runBlocking

private const val POOL = "/P/checkout"
private const val WEB1 = "/P/web1:8443"

/** The method and a part of the path of the request that fails. */
private val faults = mapOf(
    "rest-transaction" to ("PATCH" to "/mgmt/tm/transaction/"),
    "rest-read" to ("GET" to "/mgmt/tm/ltm/pool"),
)

private class Faulty(
    private val lab: FixtureDevice,
    private val fault: Pair<String, String>,
    private val apply: Boolean,
    private val status: Int,
    private val body: String,
) : Exchange {
    val sends = AtomicInteger()

    override suspend fun send(request: RestRequest): RestResponse {
        if (request.method() != fault.first || fault.second !in request.target()) return lab.answer(request)
        sends.incrementAndGet()
        if (apply) lab.answer(request)
        if (status == 0) throw IOException("no reply")
        return RestResponse.of(status, mapOf("Content-Type" to listOf("application/json")), body.toByteArray())
    }
}

private suspend fun result(work: suspend () -> String): String = try {
    work()
} catch (error: BigipException) {
    val kind = if (error is InDoubtException) "in-doubt" else "error"
    listOf(kind, error.errorClass, error.code, error.delivery, error.retry, error.retryable()).joinToString(",")
}

private fun ended(outcome: Outcome) = if (outcome.committed) "committed" else "unchanged"

private suspend fun write(adaptor: Adaptor, lab: FixtureDevice): Map<String, Any> = buildMap {
    val device = adaptor.device("east-a")
    device.transaction().use { tx ->
        tx.set(device.key("ltm/pool", POOL), listOf("members", WEB1, "ratio"), Value.of(5))
        tx.load()
        put("result", result { ended(tx.commit()) })
        put("applied", lab.ratio(POOL, WEB1).orElseThrow() == 5L)
        val run = checkNotNull(tx.run)
        val state = run.status().state()
        put("state", state)
        if (state == "in-doubt") {
            adaptor.recover()
            val later = adaptor.run(run.id)
            put("recovered", result { ended(later.outcome()) })
            put("recovered_state", later.status().state())
        }
    }
}

private suspend fun read(adaptor: Adaptor): Map<String, Any> {
    val device = adaptor.device("east-a")
    val pool = device.key("ltm/pool", POOL)
    return mapOf("result" to result {
        device.load(pool).observation(pool).orElseThrow().presence().name.lowercase()
    })
}

/** Fails one exchange of the program in each way, for bindings/tests/test_error_matrix.py. */
fun main() = runBlocking {
    for (line in generateSequence(::readlnOrNull)) {
        val (name, action, status, body) = line.split('\t')
        val route = name.substringBefore('/')
        FixtureDevice.pool(POOL, mapOf(WEB1 to 2L)).use { lab ->
            val exchange = Faulty(lab, faults.getValue(route), action == "apply", status.toInt(), body)
            Adaptor.open(mapOf("east-a" to RestDriver(Connection.exchange(exchange)))).use { adaptor ->
                val fields = if (route == "rest-read") read(adaptor) else write(adaptor, lab)
                println((listOf(name) + (fields + ("sends" to exchange.sends)).map { "${it.key}=${it.value}" })
                    .joinToString("\t"))
            }
        }
    }
}

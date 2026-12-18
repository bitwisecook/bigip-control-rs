// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The front door in Kotlin: suspend calls over the fixture device, a suspend driver and resolver,
// and a cancellation of a coroutine that stops only its wait. Run it with -ea and -Xcheck:jni.

import io.github.bitwisecook.bigip.adaptor.Desired
import io.github.bitwisecook.bigip.adaptor.Presence
import io.github.bitwisecook.bigip.adaptor.Value
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.Adaptor
import io.github.bitwisecook.bigip.kotlin.Driver
import io.github.bitwisecook.bigip.kotlin.Profile
import io.github.bitwisecook.bigip.kotlin.Providers
import io.github.bitwisecook.bigip.kotlin.Run
import io.github.bitwisecook.bigip.kotlin.Transaction
import io.github.bitwisecook.bigip.secret.SecretToken
import io.github.bitwisecook.bigip.secret.SecretValue
import io.github.bitwisecook.bigip.transport.FixtureDevice
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

const val POOL = "/P/checkout"
const val WEB1 = "/P/web1:8443"
const val WEB2 = "/P/web2:8443"

fun check(condition: Boolean, message: () -> String = { "check failed" }) {
    if (!condition) throw AssertionError(message())
}

fun fixture(): FixtureDevice = FixtureDevice.pool(POOL, linkedMapOf(WEB1 to 2L, WEB2 to 1L))

fun ratio(lab: FixtureDevice, member: String): Long = lab.ratio(POOL, member).orElseThrow()

fun ratioPath(member: String) = listOf("members", member, "ratio")

inline fun <reified T : Throwable> expect(block: () -> Unit): T {
    try {
        block()
    } catch (thrown: Throwable) {
        if (thrown is T) return thrown
        throw AssertionError("Expected ${T::class.simpleName}, got $thrown", thrown)
    }
    throw AssertionError("Expected ${T::class.simpleName}")
}

/** A suspend driver: it gives each request to the fixture, and can wait before a write. */
class Forward(private val device: FixtureDevice, private val pauseMillis: Long = 0) : Driver {
    val calls = AtomicInteger()

    override suspend fun send(request: io.github.bitwisecook.bigip.transport.RestRequest) =
        run {
            calls.incrementAndGet()
            if (pauseMillis > 0 && request.method() != "GET") delay(pauseMillis)
            device.answer(request)
        }
}

suspend fun waitForRun(tx: Transaction): Run {
    repeat(200) {
        tx.run?.let { return it }
        delay(10)
    }
    throw AssertionError("The run was not admitted")
}

suspend fun aLoadAndATransactionBlock() {
    fixture().use { lab ->
        Adaptor.open(mapOf("east-a" to Profile.fixture(lab))).use { adaptor ->
            val device = adaptor.device("east-a")
            check(device.authority == "east-a")
            val pool = device.key("ltm/pool", POOL)
            val view = device.load(pool)
            val observed = view.get(pool).orElseThrow()
            check(observed.presence() == Presence.PRESENT)
            check(observed.parts().values.first().value("ratio").orElseThrow() == Value.Number(2))

            val outcome = device.transaction("kotlin-1") {
                set(pool, ratioPath(WEB1), 5L)
                load()
                check(preview().changes().size == 1)
                commit()
            }
            check(outcome.committed && ratio(lab, WEB1) == 5L && ratio(lab, WEB2) == 1L)
            check(adaptor.run(outcome.run.id).status().state() == "committed")
            check(outcome.revert().committed && ratio(lab, WEB1) == 2L)

            val pending = expect<BigipException> {
                device.transaction {
                    converge(pool, mapOf("description" to Desired.pending("the cloud address")))
                    load()
                    qualify()
                }
            }
            check(pending.code() == "bigip.preview.pending") { pending.code() }
        }
    }
}

suspend fun aSuspendDriverCarriesASecret() {
    fixture().use { plain ->
        plain.verified().use { lab ->
            lab.addMonitor("/P/probe", 5)
            val driver = Forward(lab)
            val providers = Providers.inMemory().secrets { lookup ->
                if (lookup.location() == "probe-v1") SecretValue.of("dummy-one") else null
            }
            Adaptor.open(mapOf("east-a" to Profile.driver(driver, verifiesTls = true)), providers).use { adaptor ->
                val device = adaptor.device("east-a")
                val probe = device.key("ltm/monitor/http", "/P/probe")
                val outcome = device.transaction {
                    secret(probe, listOf("password"), SecretToken.named("probe-v1"))
                    load()
                    check(!preview().json().contains("dummy"))
                    commit()
                }
                check(outcome.committed && lab.hasPassword("/P/probe") && driver.calls.get() > 0)
                val refused = expect<BigipException> { outcome.revert() }
                check(refused.code() == "bigip.revert.irreversible") { refused.code() }
            }
        }
    }
}

suspend fun aCancellationStopsOnlyTheWait() {
    fixture().use { lab ->
        Adaptor.open(mapOf("east-a" to Profile.driver(Forward(lab, pauseMillis = 300)))).use { adaptor ->
            val device = adaptor.device("east-a")
            val pool = device.key("ltm/pool", POOL)
            device.transaction("late") {
                set(pool, ratioPath(WEB1), 6L)
                expect<TimeoutCancellationException> { withTimeout(100) { commit() } }
                val outcome = waitForRun(this).outcome()
                check(outcome.committed && ratio(lab, WEB1) == 6L && lab.commits() == 1)
            }
        }
    }
}

fun main() = runBlocking {
    aLoadAndATransactionBlock()
    aSuspendDriverCarriesASecret()
    aCancellationStopsOnlyTheWait()
    fixture().use { lab ->
        Adaptor.open(mapOf("east-a" to Profile.driver(Forward(lab, pauseMillis = 300)))).use { adaptor ->
            val device = adaptor.device("east-a")
            val pool = device.key("ltm/pool", POOL)
            device.transaction("job") {
                set(pool, ratioPath(WEB2), 4L)
                val started = CompletableDeferred<Unit>()
                val job = launch {
                    started.complete(Unit)
                    commit()
                }
                started.await()
                delay(100)
                job.cancel()
                job.join()
                check(job.isCancelled)
                check(waitForRun(this).outcome().committed && ratio(lab, WEB2) == 4L)
            }
        }
    }
    println("kotlin front: ok")
}

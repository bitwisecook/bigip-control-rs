// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Caches and lists of drivers in Kotlin, over the fixture device. Run it with -Xcheck:jni.

import io.github.bitwisecook.bigip.adaptor.Value
import io.github.bitwisecook.bigip.adaptor.View
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.errors.StaleException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.Device
import io.github.bitwisecook.bigip.kotlin.adaptor.Outcome
import io.github.bitwisecook.bigip.kotlin.adaptor.readAt
import io.github.bitwisecook.bigip.kotlin.driver.CachedDriver
import io.github.bitwisecook.bigip.kotlin.driver.Driver
import io.github.bitwisecook.bigip.kotlin.driver.DriverList
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.driver.TmshDriver
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.model.get
import io.github.bitwisecook.bigip.kotlin.model.ltm.members
import io.github.bitwisecook.bigip.kotlin.model.ltm.ratio
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.Ref
import io.github.bitwisecook.bigip.model.ltm.Pool
import io.github.bitwisecook.bigip.transport.FixtureDevice
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.runBlocking

private const val POOL = "/P/checkout"
private const val WEB1 = "/P/web1:8443"
private val CHECKOUT = Ref.to(Pool::class.java, POOL)

private fun check(condition: Boolean, message: () -> String = { "check failed" }) {
    if (!condition) throw AssertionError(message())
}

private inline fun <reified T : Throwable> expect(block: () -> Unit): T {
    try {
        block()
    } catch (thrown: Throwable) {
        if (thrown is T) return thrown
        throw AssertionError("Expected ${T::class.simpleName}, got $thrown", thrown)
    }
    throw AssertionError("Expected ${T::class.simpleName}")
}

private fun fixture(): FixtureDevice = FixtureDevice.pool(POOL, linkedMapOf(WEB1 to 2L, "/P/web2:8443" to 1L))

private fun counted(lab: FixtureDevice, calls: AtomicInteger) = RestDriver(
    Connection.exchange({ request ->
        calls.incrementAndGet()
        lab.answer(request)
    }),
)

private suspend fun with(driver: Driver, work: suspend (Device) -> Unit) =
    Adaptor.open(mapOf("east-a" to driver)).use { work(it.device("east-a")) }

private suspend fun commit(device: Device, ratio: Long): Outcome = device.transaction {
    set(CHECKOUT.ref(), listOf("members", WEB1, "ratio"), ratio)
    commit()
}

/** A change by another program, which the caches of this one do not see. */
private suspend fun changeElsewhere(lab: FixtureDevice, ratio: Long) =
    with(RestDriver(Connection.fixture(lab))) { commit(it, ratio) }

private fun ratio(view: View): Long? = view.get<Pool>(POOL).members.getValue(WEB1).ratio

private suspend fun ratio(device: Device, maxAge: Duration? = null): Long? = ratio(device.load(CHECKOUT, maxAge = maxAge))

private suspend fun aKeptAnswerServesALoad() = fixture().use { lab ->
    val calls = AtomicInteger()
    with(CachedDriver(counted(lab, calls), 1.hours)) { device ->
        val start = Clock.System.now() - 1.milliseconds
        device.load(CHECKOUT)
        val answered = Clock.System.now()
        val requests = calls.get()
        changeElsewhere(lab, 5)

        val view = device.load(CHECKOUT)
        check(ratio(view) == 2L && calls.get() == requests)
        check(view.readAt!! in start..answered) { "$start ${view.readAt} $answered" }
        val cache = device.caches().single()
        check(cache.entries > 0 && cache.bytes > 0 && cache.hits > 0 && cache.misses > 0 && cache.writes == 0L) { "$cache" }

        // With no age the device answers, and the cache keeps the new answer.
        check(ratio(device, Duration.ZERO) == 5L && ratio(device) == 5L)
        changeElsewhere(lab, 6)
        check(ratio(device, 1.hours) == 5L)
        device.clearCaches()
        check(device.caches().single().entries == 0L)
        check(ratio(device) == 6L)
        expect<IllegalArgumentException> { device.load(Pool::class, maxAge = (-1).seconds) }
    }
    check(View("east-a", mapOf(), listOf()).readAt == null)
}

private suspend fun namesComeFromTheCache() = fixture().use { lab ->
    val calls = AtomicInteger()
    with(CachedDriver(counted(lab, calls), 1.hours)) { device ->
        check(device.names(Pool::class) == listOf(CHECKOUT))
        val requests = calls.get()
        check(device.names("ltm/pool") == listOf(CHECKOUT.ref()) && calls.get() == requests)
    }
}

private suspend fun aWriteNeverUsesAKeptAnswer() = fixture().use { lab ->
    with(CachedDriver(RestDriver(Connection.fixture(lab)), 1.hours)) { device ->
        val kept = device.load(CHECKOUT)
        changeElsewhere(lab, 5)
        check(ratio(device) == 2L)

        // The value before the change is that of the device, and not the kept one.
        device.transaction {
            set(CHECKOUT.ref(), listOf("members", WEB1, "ratio"), 7L)
            load()
            val before = preview().changes().first().before().orElseThrow()
            check(before == Value.Number(5)) { "$before" }
        }

        // An adoption finds that the device changed after the kept view.
        val stale = expect<StaleException> {
            device.adopt(listOf(CHECKOUT.ref()), "shop", "ops", "CHG-1", expected = kept)
        }
        check(stale.code == "bigip.adopt.changed") { stale.code }

        // The write empties the cache.
        val outcome = commit(device, 7)
        check(ratio(device) == 7L)

        // A revert finds a later change by another program, although the cache does not have it.
        changeElsewhere(lab, 9)
        check(ratio(device) == 7L)
        expect<BigipException> { outcome.revert() }
        check(lab.ratio(POOL, WEB1).orElseThrow() == 9L)
    }
}

private suspend fun aRecoveryBehindACacheReadsFromTheDevice() = fixture().use { lab ->
    val lose = AtomicBoolean()
    val rest = RestDriver(
        Connection.exchange({ request ->
            val reply = lab.answer(request)
            val commit = request.method() == "PATCH" && request.target().startsWith("/mgmt/tm/transaction/")
            if (commit && lose.compareAndSet(true, false)) throw IllegalStateException("the reply is lost")
            reply
        }),
    )
    Adaptor.open(mapOf("east-a" to CachedDriver(rest, 1.hours))).use { adaptor ->
        val device = adaptor.device("east-a")
        check(ratio(device) == 2L)
        lose.set(true)
        expect<BigipException> { commit(device, 4) }
        check(!lose.get())
        val runs = adaptor.recover()
        check(runs.single().state() == "committed") { "$runs" }
        check(device.caches().single().writes == 0L && ratio(device) == 4L)
    }
}

private suspend fun cachesAndListsNest() = fixture().use { lab ->
    val rest = RestDriver(Connection.fixture(lab))
    val tmsh = TmshDriver(Connection.fixture(lab))
    fun cached(driver: Driver) = CachedDriver(driver, 1.hours, maxBytes = 1 shl 20)
    val trees = listOf(
        cached(DriverList(rest, tmsh)) to 1,
        DriverList(cached(rest), tmsh) to 1,
        cached(DriverList(listOf(cached(rest), cached(tmsh)))) to 3,
    )
    for ((tree, caches) in trees) {
        with(tree) { device ->
            check(device.caches().size == caches) { "${device.caches()}" }
            device.load(CHECKOUT)
            commit(device, 11)
            check(ratio(device) == 11L)
            commit(device, 12)
            check(ratio(device) == 12L)
        }
    }
}

private suspend fun aNameBelongsToARealDriver() = fixture().use { lab ->
    val over = Connection.fixture(lab)
    val rest = RestDriver(over)
    with(CachedDriver(RestDriver(over, name = "main"), 1.hours)) { device ->
        check(device.load(CHECKOUT).observation(CHECKOUT.ref()).orElseThrow().source() == "main")
    }
    val twice = expect<BigipException> { Adaptor.open(mapOf("east-a" to DriverList(rest, rest))).close() }
    check(twice.code == "bigip.adaptor.drivers") { twice.code }
    with(DriverList(rest, TmshDriver(over, name = "second"))) { device -> check(ratio(device) == 2L) }

    expect<IllegalArgumentException> { DriverList() }
    expect<IllegalArgumentException> { CachedDriver(rest, (-1).seconds) }
    expect<IllegalArgumentException> { CachedDriver(rest, 1.hours, maxBytes = 0) }
    check(CachedDriver(rest, Duration.INFINITE).maxBytes == 64L shl 20)
}

fun main(): Unit = runBlocking {
    aKeptAnswerServesALoad()
    namesComeFromTheCache()
    aWriteNeverUsesAKeptAnswer()
    aRecoveryBehindACacheReadsFromTheDevice()
    cachesAndListsNest()
    aNameBelongsToARealDriver()
    println("cache: ok")
}

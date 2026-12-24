// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The generated classes in Kotlin: a `val` for each field of a read class, a `var` for each field
// of an edit class, and `edit(target)` in a transaction block, over the fixture device. The compiler
// refuses to read a field of an edit. Run it with -ea and -Xcheck:jni.

import io.github.bitwisecook.bigip.adaptor.FieldState
import io.github.bitwisecook.bigip.errors.NotLoadedException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.Device
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.kotlin.model.kind
import io.github.bitwisecook.bigip.kotlin.model.ltm.edit
import io.github.bitwisecook.bigip.kotlin.model.ltm.loadBalancingMode
import io.github.bitwisecook.bigip.kotlin.model.ltm.description
import io.github.bitwisecook.bigip.kotlin.model.ltm.trafficAccelerationStatus
import io.github.bitwisecook.bigip.kotlin.model.ltm.members
import io.github.bitwisecook.bigip.kotlin.model.ltm.nodeLink
import io.github.bitwisecook.bigip.kotlin.model.ltm.ratio
import io.github.bitwisecook.bigip.kotlin.model.get
import io.github.bitwisecook.bigip.kotlin.model.name
import io.github.bitwisecook.bigip.kotlin.model.ref
import io.github.bitwisecook.bigip.model.BigipObject
import io.github.bitwisecook.bigip.model.ValueOrText
import io.github.bitwisecook.bigip.model.ltm.Pool
import io.github.bitwisecook.bigip.model.ltm.PoolEdit
import io.github.bitwisecook.bigip.model.ltm.PoolMember
import io.github.bitwisecook.bigip.transport.FixtureDevice
import kotlinx.coroutines.runBlocking

const val POOL = "/P/checkout"
const val WEB1 = "/P/web1:8443"
const val WEB2 = "/P/web2:8443"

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

fun fixture(): FixtureDevice = FixtureDevice.pool(POOL, linkedMapOf(WEB1 to 2L, WEB2 to 3L))

suspend fun <T> withDevice(block: suspend (FixtureDevice, Device) -> T): T =
    fixture().use { lab ->
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.fixture(lab)))).use { adaptor -> block(lab, adaptor.device("east-a")) }
    }

suspend fun checkout(device: Device): Pool {
    val pool = ref<Pool>(POOL)
    return device.load(pool).get<Pool>(POOL)
}

suspend fun aClassReadsTypedProperties() = withDevice { _, device ->
    val pool = checkout(device)
    check(pool.name == POOL && pool.kind == "ltm/pool")
    check(pool.loadBalancingMode == ValueOrText.of(Pool.LoadBalancingMode.ROUND_ROBIN)) { "${pool.loadBalancingMode}" }
    check(pool.description == null)
    check(pool.members.keys.toList() == listOf(WEB1, WEB2)) { "${pool.members}" }
    val web1: PoolMember = pool.members.getValue(WEB1)
    val ratio: Long? = web1.ratio
    check(ratio == 2L && pool.members.getValue(WEB2).ratio == 3L)
    check(web1.nodeLink?.name == "/P/web1") { "${web1.nodeLink}" }
    val any: BigipObject = pool
    check(when (any) { is Pool -> any.loadBalancingMode?.toString(); else -> null } == "round-robin")
}

suspend fun aFieldThatTheLoadDidNotReadIsAnErrorNotNull() = withDevice { _, device ->
    val pool = checkout(device)
    check(pool.fieldState("traffic-acceleration-status") == FieldState.UNREAD)
    val error = expect<NotLoadedException> { pool.trafficAccelerationStatus }
    check(error.code() == "bigip.view.not-loaded")
}

suspend fun anEditSetsAndClearsInATransactionBlock() = withDevice { lab, device ->
    val pool = checkout(device)
    val outcome = device.transaction {
        val edit: PoolEdit = edit(pool)
        edit.members[WEB1].ratio = 7
        edit.members[WEB2].clearRatio()
        commit()
    }
    check(outcome.committed)
    check(lab.ratio(POOL, WEB1).asLong == 7L && lab.ratio(POOL, WEB2).asLong == 1L)
}

suspend fun anEditOfAPoolFieldIsInThePreview() = withDevice { _, device ->
    device.transaction {
        edit(ref<Pool>(POOL)) { description = "checkout" }
        load()
        check(preview().changes().map { it.path() } == listOf(listOf("description")))
    }
}

fun main() = runBlocking {
    aClassReadsTypedProperties()
    aFieldThatTheLoadDidNotReadIsAnErrorNotNull()
    anEditSetsAndClearsInATransactionBlock()
    anEditOfAPoolFieldIsInThePreview()
    println("kotlin kinds: ok")
}

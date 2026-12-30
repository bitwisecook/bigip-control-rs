// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.RrdArchive
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.driver.RrdDataset
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.kotlin.transport.Exchange
import java.io.ByteArrayInputStream
import java.security.MessageDigest
import java.util.HexFormat
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

fun main() = runBlocking {
    val bytes = "RRD\u00000003\u0000kotlin fixture".encodeToByteArray()
    val origin = RrdArchive.Origin("east", "member", "21.1.0", "0.0.4", "boot-a")
    val request = RrdArchive.Request(RrdDataset.MEMORY, bytes.size)
    val digest = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes))
    val receipt = RrdArchive.Receipt(origin, request.dataset(), RrdArchive.Consistency.IMMUTABLE_SNAPSHOT,
        bytes.size.toLong(), digest)
    val entered = CompletableDeferred<Unit>()
    val closed = CompletableDeferred<Unit>()
    val release = CountDownLatch(1)
    fun provider(block: Boolean, sameBoot: Boolean = true) = object : RrdArchive.Provider {
        var opened = false
        override fun origin(): RrdArchive.Origin =
            if (opened && !sameBoot) RrdArchive.Origin("east", "member", "21.1.0", "0.0.4", "boot-b")
            else origin
        override fun open(expected: RrdArchive.Origin, scope: RrdArchive.Request): RrdArchive.Snapshot {
            check(expected == origin && scope == request)
            check(!opened)
            opened = true
            return object : RrdArchive.Snapshot {
                val data = object : ByteArrayInputStream(bytes) {
                    override fun read(b: ByteArray, off: Int, len: Int): Int {
                        if (block) {
                            entered.complete(Unit)
                            check(release.await(5, TimeUnit.SECONDS))
                        }
                        return super.read(b, off, len)
                    }
                }
                override fun stream() = data
                override fun receipt(): RrdArchive.Receipt {
                    check(!block) { "Cancelled copy requested a receipt" }
                    return receipt
                }
                override fun close() {
                    data.close()
                    if (block) check(closed.complete(Unit))
                }
            }
        }
    }

    val driver = RestDriver(Connection.exchange(Exchange { error("Raw RRD accessed the driver") }, verifiesTls = true))
    val archive = Adaptor.openDrivers(mapOf("east" to driver)).use { adaptor ->
        val device = adaptor.device("east")
        val copy = device.rrdArchive(origin, request, provider(false))
        try {
            device.rrdArchive(origin, request, provider(false, sameBoot = false))
            error("A changed boot was accepted")
        } catch (failure: BigipException) {
            check(failure.code() == "bigip.device.identity-changed")
        }
        val reading = launch {
            device.rrdArchive(origin, request, provider(true))
            error("Cancelled copy returned a result")
        }
        try {
            withTimeout(5_000) {
                entered.await()
                reading.cancelAndJoin()
            }
        } finally {
            release.countDown()
        }
        withTimeout(5_000) { closed.await() }
        copy
    }
    check(archive.receipt() == receipt)
    check(archive.bytes().isReadOnly && ByteArray(bytes.size).also { archive.bytes().get(it) }.contentEquals(bytes))
    println("Kotlin raw RRD: ok")
}

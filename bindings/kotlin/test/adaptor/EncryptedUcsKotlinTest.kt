// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import java.io.ByteArrayOutputStream
import java.io.OutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield

private fun openUcsFixture(fixture: EncryptedUcsTest.Fixture): Adaptor {
    val connection = Connection.exchange({ request -> fixture.send(request) }, verifiesTls = true)
        .withAccount("ucs-reader")
    return Adaptor.open(mapOf("edge" to RestDriver(connection)))
}

fun main() = runBlocking {
    val fixture = EncryptedUcsTest.Fixture(false)
    openUcsFixture(fixture).use { adaptor ->
        val staging = ByteArrayOutputStream()
        val receipt = adaptor.device("edge").downloadEncryptedUcs(EncryptedUcsTest.REQUEST, 27, staging)
        check(receipt.sha256() == EncryptedUcsTest.REQUEST.sha256())
        check(staging.toByteArray().contentEquals(EncryptedUcsTest.PAYLOAD))
    }
    val cancelling = EncryptedUcsTest.Fixture(false)
    val entered = CompletableDeferred<Unit>()
    val release = CountDownLatch(1)
    openUcsFixture(cancelling).use { adaptor ->
        val staging = object : OutputStream() {
            override fun write(value: Int) = error("Expected a chunk")
            override fun write(chunk: ByteArray) {
                entered.complete(Unit)
                check(release.await(5, TimeUnit.SECONDS))
            }
            override fun flush() = error("Cancelled output flushed")
        }
        val pending = async {
            adaptor.device("edge").downloadEncryptedUcs(EncryptedUcsTest.REQUEST, 27, staging)
        }
        try {
            withTimeout(5_000) { entered.await() }
            pending.cancel()
            yield()
            check(!pending.isCompleted)
        } finally {
            release.countDown()
        }
        withTimeout(5_000) { pending.join() }
        check(pending.isCancelled && cancelling.parts() == 1)
    }
    println("Kotlin encrypted UCS: verified staging and coroutine cancellation")
}

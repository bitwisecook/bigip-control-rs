// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.WorkloadAssociations.Match
import io.github.bitwisecook.bigip.kotlin.adaptor.WorkloadAssociations.ObjectId
import io.github.bitwisecook.bigip.kotlin.adaptor.WorkloadAssociations.Source
import io.github.bitwisecook.bigip.kotlin.adaptor.WorkloadAssociations.WorkloadId
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import java.io.IOException
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield

fun main() = runBlocking {
    val requests = AtomicInteger()
    val driver = RestDriver(Connection.exchange(mine = {
        requests.incrementAndGet()
        error("Workload lookup accessed the device")
    }))
    Adaptor.openDrivers(mapOf("east" to driver, "west" to driver)).use { adaptor ->
        adaptor.estate().use { estate ->
            val workload = WorkloadId("registry", "café 🚀 checkout")
            val key = Key("ltm/pool", "/Tenant/pool").part("ltm/pool/members", "/Tenant/a:443")
            val target = ObjectId("east", key)
            val match = Match(workload, target)
            val candidate = Match(workload, ObjectId("west", key), "two owners")
            val source = Source("registry", listOf(match, candidate), revision = "r7")
            val partial = Source("discovery", emptyList(), partialReason = "offline")
            val report = estate.workloadAssociations(workload) { selected ->
                yield()
                check(selected == workload)
                listOf(source, partial)
            }
            check(report.lookup == workload && report.sources.toSet() == setOf(source, partial))
            val reverse = source.copy(associations = listOf(match))
            check(estate.workloadAssociations(target) { selected ->
                yield()
                check(selected == target)
                listOf(reverse)
            }.sources == listOf(reverse))

            val cause = IOException("private resolver message")
            try {
                estate.workloadAssociations(workload) { yield(); throw cause }
                error("Provider failure produced a report")
            } catch (failure: BigipException) {
                check(failure.code() == "bigip.observation.invalid")
                check(failure.cause === cause && !failure.message.orEmpty().contains(cause.message!!))
            }

            val entered = CompletableDeferred<Unit>()
            val retired = CompletableDeferred<Unit>()
            val lookup = launch {
                estate.workloadAssociations(target) {
                    try {
                        entered.complete(Unit)
                        awaitCancellation()
                    } finally {
                        retired.complete(Unit)
                    }
                }
            }
            withTimeout(5_000) {
                entered.await()
                lookup.cancelAndJoin()
                retired.await()
            }
            check(estate.workloadAssociations(workload) { emptyList() }.sources.isEmpty())
        }
    }
    check(requests.get() == 0)
    println("Kotlin workload associations: ok")
}

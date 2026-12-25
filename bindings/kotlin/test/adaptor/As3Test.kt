// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.TemporaryFile
import io.github.bitwisecook.bigip.adaptor.TenantChange
import io.github.bitwisecook.bigip.errors.UnsupportedException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.Transaction
import io.github.bitwisecook.bigip.kotlin.adaptor.reason
import io.github.bitwisecook.bigip.kotlin.adaptor.storedKey
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.errors.text
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.kotlin.transport.Exchange
import io.github.bitwisecook.bigip.transport.RestResponse
import java.nio.file.Files
import java.nio.file.Path
import java.util.Optional
import kotlinx.coroutines.runBlocking

/** Answers from the lines of replies.tsv: the method, the path, the status and the body. */
fun replies(file: Path): Exchange {
    val replies = Files.readAllLines(file).associate { line ->
        val (method, path, status, body) = line.split("\t", limit = 4)
        "$method $path" to
            RestResponse.of(status.toInt(), mapOf("Content-Type" to listOf("application/json")), body.toByteArray())
    }
    return Exchange { request -> replies.getValue("${request.method()} ${request.target().substringBefore('?')}") }
}

suspend fun showsTheObjects(change: Transaction, operation: String) = change.use {
    check(it.tenantReviews().isEmpty())
    it.compare()
    val review = it.tenantReviews().single()
    check(review.version() == "3.56.0-10" && review.storedKey == null && review.drift().isEmpty()) { "$review" }
    val made = review.changes().single()
    check(made.effect() == TenantChange.Effect.CREATE && made.key().name() == "/Shop/A1/web") { "$made" }
    try {
        it.qualify()
        throw AssertionError("no refusal")
    } catch (refused: UnsupportedException) {
        check(refused.code == "bigip.qualify.capability" && operation in refused.text) { refused.text }
    }
}

fun check(condition: Boolean, message: () -> String = { "check failed" }) {
    if (!condition) throw AssertionError(message())
}

fun main(args: Array<String>) = runBlocking {
    val folder = Path.of(args[0])
    val driver = RestDriver(Connection.exchange(replies(folder.resolve("replies.tsv"))))
    Adaptor.open(mapOf("east-a" to driver)).use { adaptor ->
        val device = adaptor.device("east-a")
        val declaration = Files.readString(folder.resolve("declaration.json"))
        showsTheObjects(device.as3Workload(declaration, "Shop", owner = "payments"), "deploy@3.56.0-10")
        val application = device.fastRender(Files.readString(folder.resolve("render.json")))
        check(application.name() == "A1" && application.tenant() == "Shop") { "$application" }
        showsTheObjects(device.fastWorkload(application, owner = "payments"), "deploy-application@3.56.0-10")
        device.as3Retirement("Shop", "payments", "retire").use { check(it.requestId == "retire") }
        device.fastRetirement("Shop", "A1", "payments").use { check(it.requestId.isNotEmpty()) }
    }
    check(TemporaryFile("/Common/x", "removed", Optional.empty()).reason == null)
    println("as3: ok")
}

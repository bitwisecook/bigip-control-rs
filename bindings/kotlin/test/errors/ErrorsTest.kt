// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Reads the shared error fixtures from bindings/tests/test_errors.py, one case a line: the name, a
// tab and the record. Prints what the Kotlin properties give for each case, as one JSON line, for
// the checker to compare with the table. It also checks the fields of each subtype.

import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.errors.ConflictException
import io.github.bitwisecook.bigip.errors.InDoubtException
import io.github.bitwisecook.bigip.errors.LostRaceException
import io.github.bitwisecook.bigip.errors.NotFoundException
import io.github.bitwisecook.bigip.errors.PartialException
import io.github.bitwisecook.bigip.errors.RefusedException
import io.github.bitwisecook.bigip.errors.UnavailableException
import io.github.bitwisecook.bigip.kotlin.errors.attempt
import io.github.bitwisecook.bigip.kotlin.errors.attempts
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.errors.delivery
import io.github.bitwisecook.bigip.kotlin.errors.device
import io.github.bitwisecook.bigip.kotlin.errors.errorClass
import io.github.bitwisecook.bigip.kotlin.errors.errorOf
import io.github.bitwisecook.bigip.kotlin.errors.lastAttempt
import io.github.bitwisecook.bigip.kotlin.errors.messageId
import io.github.bitwisecook.bigip.kotlin.errors.nativeStatus
import io.github.bitwisecook.bigip.kotlin.errors.nativeText
import io.github.bitwisecook.bigip.kotlin.errors.operation
import io.github.bitwisecook.bigip.kotlin.errors.outcomes
import io.github.bitwisecook.bigip.kotlin.errors.retry
import io.github.bitwisecook.bigip.kotlin.errors.retryAfter
import io.github.bitwisecook.bigip.kotlin.errors.retryClass
import io.github.bitwisecook.bigip.kotlin.errors.run
import io.github.bitwisecook.bigip.kotlin.errors.source
import io.github.bitwisecook.bigip.kotlin.errors.step
import io.github.bitwisecook.bigip.kotlin.errors.target
import io.github.bitwisecook.bigip.kotlin.errors.winner
import java.io.UncheckedIOException
import java.util.concurrent.CancellationException
import java.util.concurrent.CompletionException
import kotlin.time.Duration.Companion.seconds

/** JDK types of a network failure, a timeout or a cancellation. An error in doubt is none of them. */
private val never = listOf(UncheckedIOException::class.java, CancellationException::class.java,
    CompletionException::class.java)

private fun quote(value: String?): String = if (value == null) "null" else buildString {
    append('"')
    for (c in value) {
        when {
            c == '"' || c == '\\' -> append('\\').append(c)
            c < ' ' -> append("\\u%04x".format(c.code))
            else -> append(c)
        }
    }
    append('"')
}

private fun describe(error: BigipException): List<Pair<String, String>> = listOf(
    "type" to quote(error.javaClass.simpleName.replace("Exception", "Error")),
    "code" to quote(error.code),
    "class" to quote(error.errorClass),
    "retry" to quote(error.retry),
    "retry_after" to (error.retryAfter?.inWholeSeconds?.toString() ?: "null"),
    "delivery" to quote(error.delivery),
    "retryable" to error.retryable().toString(),
    "in_doubt" to (error is InDoubtException).toString(),
    "device" to quote(error.device),
    "source" to quote(error.source),
    "operation" to quote(error.operation),
    "attempts" to error.attempts.size.toString(),
    "cause" to quote((error.cause as? BigipException)?.code),
)

/** Checks the fields of each subtype that the checker does not see. */
private fun check(name: String, error: BigipException) {
    check(error.target == "ltm pool /P/checkout") { "$name: ${error.target}" }
    when (name) {
        "lost-race" -> check(error is ConflictException && (error as LostRaceException).winner == "run-7.2")
        "refused" -> {
            val refused = error as RefusedException
            check(refused.step == "ltm pool /P/checkout")
            check(refused.messageId == "0000abcd" && refused.nativeText == "a value is not valid")
            check(refused.nativeStatus == 400)
        }
        "unavailable-not-sent" -> {
            val first = error.attempts.first()
            check(first.at().toEpochMilli() == 1797000000000L && first.code() == "bigip.transport.refused")
            check(error.retryAfter == 1.seconds)
        }
        "in-doubt" -> {
            val doubt = error as InDoubtException
            check(!doubt.retryable() && doubt.run == "run-5960e00da0bef2c5")
            check(doubt.attempt == "run-5960e00da0bef2c5.7" && doubt.retryClass == "once")
            val last = checkNotNull(doubt.lastAttempt)
            check(last.errorClass() == "unavailable" && last.delivery() == "maybe-delivered")
        }
        "partial" -> {
            val partial = error as PartialException
            check(!partial.retryable())
            val (first, second) = partial.outcomes
            check(first == ("east-a" to null))
            val failed = checkNotNull(second.second)
            check(second.first == "east-b" && failed is UnavailableException && failed.retryable())
            check(partial.suppressed.toList() == listOf(failed))
        }
        "integrity-with-cause" -> {
            val cause = error.cause
            check(cause is NotFoundException && cause.code == "bigip.rest.404" && !cause.retryable())
        }
        else -> check(error.cause == null && error.suppressed.isEmpty()) { name }
    }
}

fun main() {
    generateSequence(::readlnOrNull).filter { it.isNotBlank() }.forEach { line ->
        val (name, record) = line.split('\t', limit = 2)
        val made = errorOf(record)
        val fields = mutableListOf("name" to quote(name))
        if (made is BigipException) {
            fields += describe(made)
            check(name, made)
        } else {
            // Java and Kotlin give the native cancellation in place of CancelledError.
            check(made is CancellationException && made.message!!.startsWith("bigip.call.cancelled: "))
            fields += "type" to quote("CancelledError")
        }
        // The type of errorOf is RuntimeException: Java has single inheritance, and it is the base.
        fields += "builtin" to "[\"RuntimeException\"]"
        if (made is InDoubtException || made is PartialException) {
            fields += "never" to never.filter { it.isInstance(made) }.joinToString(",", "[", "]") { quote(it.simpleName) }
        }
        println(fields.joinToString(",", "{", "}") { (key, value) -> "${quote(key)}:$value" })
    }
}

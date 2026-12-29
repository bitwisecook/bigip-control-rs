// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The fields of an error as Kotlin properties. The errors are the Java types: a `when` over the
// sealed `BigipException` can be complete. An absent field is null, not an empty `Optional`.
// `retryable()` stays a function: it is the one retry question. `cause` gives the error of the
// layer below.

package io.github.bitwisecook.bigip.kotlin.errors

import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.errors.InDoubtException
import io.github.bitwisecook.bigip.errors.LostRaceException
import io.github.bitwisecook.bigip.errors.PartialException
import io.github.bitwisecook.bigip.errors.RefusedException
import kotlin.time.Duration
import kotlin.time.toKotlinDuration

/** Makes the exception of a record that a program kept, with the same type, fields and cause chain. */
fun errorOf(record: String): RuntimeException = BigipException.fromRecord(record)

/** The stable code with a namespace, such as `bigip.preview.changed`. */
val BigipException.code: String get() = code()

/** The class of the taxonomy, such as `stale`. */
val BigipException.errorClass: String get() = errorClass()

/** The redacted line for a person, with no code. */
val BigipException.text: String get() = text()

/** The retry advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
val BigipException.retry: String get() = retry()

/** The delay of the advice `after-delay`, or null. */
val BigipException.retryAfter: Duration? get() = retryAfter().map { it.toKotlinDuration() }.orElse(null)

/** The retry class of the step, such as `once`, or null. */
val BigipException.retryClass: String? get() = retryClass().orElse(null)

/** `not-sent`, `maybe-delivered` or `answered`, or empty text. */
val BigipException.delivery: String get() = delivery()

/** The name of the operation, such as `adaptor.commit`, or null. */
val BigipException.operation: String? get() = operation().orElse(null)

/** The object that the error is about, or null. */
val BigipException.target: String? get() = target().orElse(null)

/** The authority of the device, or null. */
val BigipException.device: String? get() = device().orElse(null)

/** The layer and the driver, such as `driver:rest`, or null. */
val BigipException.source: String? get() = source().orElse(null)

/**
 * The run ID carried by this SDK failure, or `null`.
 *
 * For an [InDoubtException], save the ID. In an active coroutine, use
 * [io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor.run] with the same journal.
 * Its [io.github.bitwisecook.bigip.kotlin.adaptor.Run.status] reads the record.
 * Await [io.github.bitwisecook.bigip.kotlin.adaptor.Run.outcome] to continue that run.
 *
 * After coroutine cancellation, inspect the original
 * [io.github.bitwisecook.bigip.kotlin.adaptor.Transaction.run] property for an admitted handle.
 *
 * <a id="kotlin-error-run-recovery"></a>
 *
 * <a href="../../../bindings/kotlin/docs/errors-and-recovery.html#reopen-the-admitted-run">Open the original run</a> ·
 * <a href="../../../bindings/kotlin/docs/errors-and-recovery.html#rehearse-a-lost-reply">Run the lost-reply fixture</a> ·
 * <a href="../../../python-api/glossary.html#term-In-doubt">In doubt</a>
 */
val BigipException.run: String? get() = run().orElse(null)

/** The HTTP status of the device, or null. For people and tests only. */
val BigipException.nativeStatus: Int? get() = nativeInfo().status().let { if (it.isPresent) it.asInt else null }

/** The message ID of the device, such as `01020066`, or null. For people and tests only. */
val BigipException.messageId: String? get() = nativeInfo().messageId().orElse(null)

/** The redacted native text, or null. For people and tests only. */
val BigipException.nativeText: String? get() = nativeInfo().text().orElse(null)

/** The failed tries of the exchange, oldest first. */
val BigipException.attempts: List<BigipException.Attempt> get() = attempts()

/** The whole record as JSON. */
val BigipException.record: String get() = record()

/** The step that the device refused, or null. */
val RefusedException.step: String? get() = step().orElse(null)

/** An opaque reference to the attempt, for a person, or null. */
val InDoubtException.attempt: String? get() = attempt().orElse(null)

/** The class, the delivery and the code of the last try, or null. It never changes the type. */
val InDoubtException.lastAttempt: BigipException.LastAttempt? get() = lastAttempt().orElse(null)

/** The ID of the run that won, or null. */
val LostRaceException.winner: String? get() = winner().orElse(null)

/** Each item or participant in order, with its error or null if it succeeded. */
val PartialException.outcomes: List<Pair<String, BigipException?>>
    get() = outcomes().map { it.name() to it.error().orElse(null) }

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.LogReader as JavaLogReader
import java.time.Instant

/** The native file selected by the host. */
typealias LogSource = JavaLogReader.Source

/** A configuration, monitor, session, or continuity signal. */
typealias LogKind = JavaLogReader.Kind

/** The verified member and native file feeding a reader. */
data class LogOrigin(
    val source: LogSource,
    val authority: String,
    val member: String,
    val version: String,
    val build: String,
)

/** A hint or gap. An absent value is null. */
data class LogEvidence(
    val kind: LogKind,
    val code: String?,
    val pool: String?,
    val member: String?,
)

/** Owned evidence at a host receipt time in millisecond precision. */
data class LogBatch(
    val origin: LogOrigin,
    val receivedAt: Instant,
    val evidence: List<LogEvidence>,
)

/**
 * Decodes one provisioned, newline-framed BIG-IP log in process. Call
 * [interrupted] after losing continuity and reconcile the affected source.
 */
class LogReader(private val origin: LogOrigin) : AutoCloseable {
    private val reader = JavaLogReader(
        JavaLogReader.Origin(origin.source, origin.authority, origin.member, origin.version, origin.build),
    )

    /** Supplies a chunk of at most 16 KiB. Send chunks in stream order. */
    fun push(bytes: ByteArray, receivedAt: Instant): LogBatch =
        copy(reader.push(bytes, receivedAt))

    /** Discards a partial record and returns a batch carrying one gap. */
    fun interrupted(receivedAt: Instant): LogBatch =
        copy(reader.interrupted(receivedAt))

    /** Releases the native reader. Earlier batches remain usable. */
    override fun close() = reader.close()

    private fun copy(batch: JavaLogReader.Batch): LogBatch =
        LogBatch(origin, batch.receivedAt(), batch.evidence().map { event ->
            LogEvidence(event.kind(), event.code().orElse(null), event.pool().orElse(null), event.member().orElse(null))
        })
}

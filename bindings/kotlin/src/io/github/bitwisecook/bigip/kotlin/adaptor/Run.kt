// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.AsyncOutcome
import io.github.bitwisecook.bigip.adaptor.AsyncRun
import io.github.bitwisecook.bigip.adaptor.RunStatus
import io.github.bitwisecook.bigip.adaptor.TemporaryFile
import kotlinx.coroutines.future.await

/** A durable run. */
class Run internal constructor(private val run: AsyncRun) {
    /** The run ID, which [Adaptor.run] finds from another process. */
    val id: String get() = run.id()

    /** The status, from the journal only. */
    suspend fun status(): RunStatus = run.status().await()

    /** Continues the run until it has an outcome or is in doubt. A cancellation stops the wait only. */
    suspend fun outcome(): Outcome = Outcome(run.outcome().await())

    /** Asks the core to stop the run at the next safe point. */
    suspend fun stop(): RunStatus = run.stop().await()

    /** The temporary files that the AS3 deployment made. Empty while the run has no result. Journal only. */
    suspend fun temporaryFiles(): List<TemporaryFile> = run.temporaryFiles().await()

    override fun toString(): String = "Run[$id]"
}

/** The outcome of a run. */
class Outcome internal constructor(private val outcome: AsyncOutcome) {
    /** True when the run committed, false when the device already had the values. */
    val committed: Boolean get() = outcome.committed()

    /** The attempt that committed, or null. */
    val attempt: String? get() = outcome.attempt().orElse(null)

    /** The run of the outcome. */
    val run: Run get() = Run(outcome.run())

    /** Accepts the steps of the revert that have no inverse. No I/O. */
    fun acceptIrreversible() = outcome.acceptIrreversible()

    /** Accepts a revert that runs as ordered groups. No I/O. */
    fun acceptOrdered() = outcome.acceptOrdered()

    /** Refuses each step of the revert that has no inverse, also after an accept. No I/O. */
    fun forbidIrreversible() = outcome.forbidIrreversible()

    /** Restores the values before the run, in a new transaction. */
    suspend fun revert(): Outcome = Outcome(outcome.revert().await())

    override fun toString(): String = "Outcome[committed=$committed]"
}

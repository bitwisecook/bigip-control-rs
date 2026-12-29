// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.AsyncOutcome
import io.github.bitwisecook.bigip.adaptor.AsyncRun
import io.github.bitwisecook.bigip.adaptor.RunStatus
import io.github.bitwisecook.bigip.adaptor.TemporaryFile
import kotlinx.coroutines.future.await

/**
 * Identifies an admitted change. The run can continue after its caller stops waiting.
 *
 * A transaction's [Transaction.run] property is a synchronous lookup. [Adaptor.run]
 * suspends while it opens a named record in the journal. This can reopen a run in
 * another process when the journal is durable.
 *
 * Read [id] synchronously. [status] suspends while it reads the journal. [outcome]
 * suspends while it continues the named run to a result or reports that it remains in
 * doubt. Cancel the coroutine to end its wait. Use [stop] to request a safe stop.
 *
 * <a id="kotlin-run-recovery-diagram"></a>
 *
 * <a href="../../../../bindings/kotlin/docs/errors-and-recovery.html#run-recovery-flow"><img src="../../../../docs/guides/execution-flow.svg" alt="The same run retains its identity through an uncertain attempt."/></a>
 *
 * <a href="../../../../python-api/glossary.html#term-Journal">Journal</a> ·
 * <a href="../../../../python-api/glossary.html#term-In-doubt">In doubt</a> ·
 * <a href="../../../../docs/design/async-calls.html#recovering-an-admitted-run">Same-run recovery design</a>
 *
 * <a id="kotlin-run-recovery-example"></a>
 *
 * ## Resolve a lost reply using the recorded run
 *
 * Save the run ID from the caught `InDoubtException`. In an active coroutine,
 * use the same journal to inspect and resolve that run.
 *
 * ```kotlin
 * val original = adaptor.run(runId)
 * val recorded = original.status()
 * val settled = original.outcome()
 * println("${recorded.state()} ${settled.committed}")
 * ```
 *
 * The named-run case prints `in-doubt true` with one fixture commit request.
 * <a href="../../../../bindings/kotlin/docs/errors-and-recovery.html#rehearse-a-lost-reply">Run the complete lost-reply scenario</a>.
 */
class Run internal constructor(private val run: AsyncRun) {
    /** The run ID, which [Adaptor.run] finds from another process. */
    val id: String get() = run.id()

    /**
     * Suspends to read a snapshot from the journal. It makes no device request.
     *
     * <a href="../../../../bindings/kotlin/docs/errors-and-recovery.html#reopen-the-admitted-run">Read the original run after a lost reply</a>.
     */
    suspend fun status(): RunStatus = run.status().await()

    /**
     * Suspends to read the recorded outcome or continue this run. An unfinished run can contact
     * the device and can remain in doubt. Cancelling the coroutine ends the wait.
     *
     * <a href="../../../../bindings/kotlin/docs/errors-and-recovery.html#time-out-the-wait-after-admission">Time out and rejoin an outcome wait</a>
     * · <a href="../../../../bindings/kotlin/docs/errors-and-recovery.html#rehearse-a-lost-reply">Run the lost-reply fixture</a>.
     */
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

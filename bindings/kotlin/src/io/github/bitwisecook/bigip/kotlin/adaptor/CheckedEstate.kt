// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.AsyncEstate
import io.github.bitwisecook.bigip.adaptor.EstateStageOutcome
import io.github.bitwisecook.bigip.adaptor.EstateStageStatus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.future.await
import kotlinx.coroutines.future.future
import kotlinx.coroutines.supervisorScope

/** What to do if a participant refuses the change. */
typealias EstateFailurePolicy = AsyncEstate.FailurePolicy

/**
 * Runs checked stages through an adaptor. The stage can switch its participants at different times.
 * For recovery in another process, open the adaptor with a durable journal.
 */
class CheckedEstate internal constructor(private val estate: AsyncEstate) : AutoCloseable {
    /** Drafts a stage in authority order. No I/O. */
    fun stage(
        release: String,
        name: String,
        authorities: List<String>,
        policy: EstateFailurePolicy = EstateFailurePolicy.REVERT,
    ): Stage = Stage(estate.stage(release, name, authorities, policy))

    /** Suspends while it reads one journal record. Sends no device request. */
    suspend fun status(id: String): EstateStageStatus = estate.status(id).await()

    /** Continues unfinished stages in the journal. This can switch or restore participants. */
    suspend fun recover(): List<EstateStageStatus> = estate.recover().await()

    /**
     * Resolves read-only relationships across the registered authorities. The resolver
     * runs as a child of the caller and can suspend. Cancel the call or use
     * [kotlinx.coroutines.withTimeout] to stop it. An empty list means no source coverage.
     */
    suspend fun workloadAssociations(
        lookup: WorkloadAssociations.Lookup,
        resolver: suspend (WorkloadAssociations.Lookup) -> List<WorkloadAssociations.Source>,
    ): WorkloadAssociations.Report = supervisorScope {
        val report = estate.workloadAssociations(WorkloadAssociations.encode(lookup)) { selected ->
            future { resolver(WorkloadAssociations.decode(selected)).map(WorkloadAssociations::encode) }
        }.await()
        WorkloadAssociations.decode(report)
    }

    /** Releases the estate handle. */
    override fun close() = estate.close()

    /** Local draft of a multi-authority stage. */
    class Stage internal constructor(private val stage: AsyncEstate.Stage) : AutoCloseable {
        /** The stage ID, available before preparation. */
        val id: String get() = stage.id()

        /** Copies an unsubmitted device draft into the participant for its authority. No I/O. */
        fun use(draft: Transaction) = stage.use(draft.draft)

        /** Reads the participants. Returns the traffic guarantee and previews as JSON. */
        suspend fun preview(): String = stage.preview().await()

        /**
         * Prepares the participants and stops before the durable decision. If the wait stops,
         * retain [id] and check [CheckedEstate.status] before retrying.
         */
        suspend fun prepare(): Prepared {
            val pending = stage.prepare()
            try {
                return Prepared(pending.await())
            } catch (cancelled: CancellationException) {
                // A delivered future can still lose the coroutine's result-delivery race.
                if (pending.isDone && !pending.isCompletedExceptionally) pending.getNow(null)?.close()
                throw cancelled
            }
        }

        /** Releases the local draft. */
        override fun close() = stage.close()
    }

    /** Carries prepared state for one commit or stop. */
    class Prepared internal constructor(private val prepared: AsyncEstate.Prepared) : AutoCloseable {
        /** The stage ID. */
        val id: String get() = prepared.id()

        /**
         * Records the durable decision, then switches the participants. If the wait stops,
         * inspect the same stage ID and continue it with [CheckedEstate.recover].
         */
        suspend fun commit(): List<EstateStageOutcome> = prepared.commit().await()

        /** Stops the stage before a commit decision. */
        suspend fun stop(): EstateStageStatus = prepared.stop().await()

        /** Releases the handle. Call [stop] to request an abort. */
        override fun close() = prepared.close()
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.List;
import java.util.Objects;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeText;

/**
 * Runs checked stages across the adaptor's authorities and journal.
 * Open this handle with {@link AsyncAdaptor#estate()}. It has no DNS traffic switch.
 * Participants may switch at different times. Use a durable journal to recover in another process.
 */
public final class AsyncEstate implements AutoCloseable {
    private final NativeMemory handle;
    private final Cleaner.Cleanable cleanable;
    private final Executor executor;

    AsyncEstate(long pointer, Executor executor) {
        handle = new NativeMemory("estate", pointer, Native::estateFree);
        cleanable = NativeMemory.own(this, handle);
        this.executor = executor;
    }

    /** What to do if a participant refuses after the commit decision. */
    public enum FailurePolicy {
        /** Switch back the participants that committed. */ REVERT("revert"),
        /** Keep the participants that switched and report the others for a decision. */ HOLD("hold"),
        /** Prepare the refused participant again and switch it. */ RETRY("retry");

        private final String word;
        FailurePolicy(String word) { this.word = word; }
    }

    /**
     * Drafts a stage in authority order. No I/O.
     *
     * @param release release name
     * @param name stage name
     * @param authorities distinct adaptor authorities in switch order
     * @param policy failure policy
     * @return the owned local draft
     */
    public Stage stage(String release, String name, List<String> authorities, FailurePolicy policy) {
        var releaseText = NativeText.encode(release, "release");
        var nameText = NativeText.encode(name, "stage");
        var names = ToNative.texts(authorities, "authority");
        var policyText = NativeText.encode(Objects.requireNonNull(policy, "policy").word, "failure policy");
        return new Stage(handle.use(pointer -> Native.estateStage(pointer, releaseText, nameText, names, policyText)),
            executor);
    }

    /**
     * Reads the current journal status for a known stage. Sends no device request.
     *
     * @param id the ID of the estate stage
     * @return a snapshot of the journal record
     */
    public BigipFuture<EstateStageStatus> status(String id) {
        var name = NativeText.encode(id, "stage ID");
        return NativeCall.start(executor, call -> handle.use(pointer ->
            EstateStageStatus.decode(NativeText.decode(Native.estateStatus(pointer, name, call)))));
    }

    /**
     * Continues unfinished stages in the journal. This can switch or restore participants.
     *
     * @return the status of each stage it processed
     */
    public BigipFuture<List<EstateStageStatus>> recover() {
        return NativeCall.start(executor, call -> handle.use(pointer ->
            EstateStageStatus.decodeMany(NativeText.decode(Native.estateRecover(pointer, call)))));
    }

    /**
     * Resolves read-only relationships across the registered authorities. Use the original
     * future to cancel or time out the lookup and its pending resolver.
     * @param lookup a workload or an authority-qualified object
     * @param resolver the provider of source observations
     * @return the validated report
     */
    public BigipFuture<WorkloadAssociations.Report> workloadAssociations(
        WorkloadAssociations.Lookup lookup, WorkloadAssociations.AsyncResolver resolver) {
        Objects.requireNonNull(lookup, "lookup");
        Objects.requireNonNull(resolver, "resolver");
        return NativeCall.start(executor, call -> handle.use(estate ->
            WorkloadAssociations.lookup(estate, lookup, resolver, call)));
    }

    /** Releases this estate handle. Stage handles retain their native state. */
    @Override public void close() { cleanable.clean(); }

    /** Local draft of a multi-authority stage. {@link #prepare} can contact the participants. */
    public static final class Stage implements AutoCloseable {
        private final NativeMemory handle;
        private final Cleaner.Cleanable cleanable;
        private final Executor executor;
        private final String id;

        private Stage(long pointer, Executor executor) {
            handle = new NativeMemory("estate stage", pointer, Native::estateStageFree);
            cleanable = NativeMemory.own(this, handle);
            this.executor = executor;
            id = NativeText.decode(handle.use(Native::estateStageId));
        }

        /** {@return the stage ID, available before preparation} */
        public String id() { return id; }

        /**
         * Copies an unsubmitted device draft into the participant for its authority. No I/O.
         *
         * @param participant draft from a device named in the stage
         */
        public void use(Draft participant) {
            Objects.requireNonNull(participant, "participant");
            handle.use(stage -> participant.handle.use(draft -> {
                Native.estateStageUseDraft(stage, draft);
                return null;
            }));
        }

        /**
         * Reads and checks the participant plans without switching them.
         *
         * @return the traffic guarantee and participant previews as JSON
         */
        public BigipFuture<String> preview() {
            return NativeCall.start(executor, call -> handle.use(stage ->
                NativeText.decode(Native.estateStagePreview(stage, call))));
        }

        /**
         * Prepares the participants and stops before the durable decision. Saves no commit
         * decision. Keep {@link #id} if a cancelled wait prevents receipt of the prepared handle,
         * and inspect {@link AsyncEstate#status} before any retry.
         *
         * @return the prepared stage to commit or stop
         */
        public BigipFuture<Prepared> prepare() {
            return NativeCall.start(executor, call -> handle.use(stage ->
                new Prepared(Native.estateStagePrepare(stage, call), id, executor)), Prepared::close);
        }

        /** Releases the draft. Does not stop a prepared stage. */
        @Override public void close() { cleanable.clean(); }
    }

    /** A prepared stage awaiting one commit or stop. */
    public static final class Prepared implements AutoCloseable {
        private final NativeMemory handle;
        private final Cleaner.Cleanable cleanable;
        private final Executor executor;
        private final String id;

        private Prepared(long pointer, String id, Executor executor) {
            handle = new NativeMemory("prepared estate stage", pointer, Native::estatePreparedFree);
            cleanable = NativeMemory.own(this, handle);
            this.id = id;
            this.executor = executor;
        }

        /** {@return the stage ID} */
        public String id() { return id; }

        /**
         * Records the durable decision, then switches the participants. Consumes this handle's
         * prepared state. If the wait stops, inspect the same stage ID and recover from the journal.
         *
         * @return the outcomes in switch order
         */
        public BigipFuture<List<EstateStageOutcome>> commit() {
            return NativeCall.start(executor, call -> handle.use(stage ->
                EstateStageOutcome.decodeMany(NativeText.decode(Native.estatePreparedCommit(stage, call)))));
        }

        /**
         * Stops the stage before a commit decision. Consumes this handle's prepared state.
         *
         * @return the journal status after the abort
         */
        public BigipFuture<EstateStageStatus> stop() {
            return NativeCall.start(executor, call -> handle.use(stage ->
                EstateStageStatus.decode(NativeText.decode(Native.estatePreparedStop(stage, call)))));
        }

        /** Releases the prepared handle. Use {@link #stop} for a deliberate abort. */
        @Override public void close() { cleanable.clean(); }
    }
}

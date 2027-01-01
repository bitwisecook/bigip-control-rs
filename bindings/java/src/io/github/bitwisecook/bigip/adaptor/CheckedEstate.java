// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Objects;
import java.util.concurrent.CompletableFuture;

/** Blocking API for an adaptor's checked estate stages. Open it with {@link Adaptor#estate()}. */
public final class CheckedEstate implements AutoCloseable {
    private static final String INTERRUPTED = "The wait stopped. Inspect the same estate stage in the journal";
    private final AsyncEstate estate;

    CheckedEstate(AsyncEstate estate) { this.estate = estate; }

    /**
     * Drafts a stage. No I/O.
     *
     * @param release release name
     * @param name stage name
     * @param authorities authorities in switch order
     * @param policy failure policy
     * @return the local draft
     */
    public Stage stage(String release, String name, List<String> authorities, AsyncEstate.FailurePolicy policy) {
        return new Stage(estate.stage(release, name, authorities, policy));
    }

    /**
     * Reads one journal snapshot without contacting a device.
     * @param id stage ID
     * @return the journal status
     */
    public EstateStageStatus status(String id) { return NativeCall.await(estate.status(id), INTERRUPTED); }

    /** {@return the results of continuing unfinished stages in the journal} */
    public List<EstateStageStatus> recover() { return NativeCall.await(estate.recover(), INTERRUPTED); }

    /**
     * Resolves read-only relationships. An interrupt stops the lookup and interrupts its resolver.
     * @param lookup a workload or an authority-qualified object
     * @param resolver the provider of source observations
     * @return the validated report
     */
    public WorkloadAssociations.Report workloadAssociations(
        WorkloadAssociations.Lookup lookup, WorkloadAssociations.Resolver resolver) {
        Objects.requireNonNull(resolver, "resolver");
        return NativeCall.await(estate.workloadAssociations(lookup,
            selector -> CompletableFuture.completedFuture(resolver.observe(selector))), "The workload lookup stopped");
    }

    /** Releases the estate handle. */
    @Override public void close() { estate.close(); }

    /** A local stage draft. See {@link AsyncEstate.Stage} for operation effects. */
    public static final class Stage implements AutoCloseable {
        private final AsyncEstate.Stage stage;

        private Stage(AsyncEstate.Stage stage) { this.stage = stage; }

        /** {@return the stage ID before preparation} */
        public String id() { return stage.id(); }

        /**
         * Copies the draft for one participant. No I/O.
         * @param participant an unsubmitted device draft
         */
        public void use(Draft participant) { stage.use(participant); }

        /** {@return the participant previews and traffic guarantee as JSON} */
        public String preview() { return NativeCall.await(stage.preview(), INTERRUPTED); }

        /** {@return the stage prepared up to its durable decision} */
        public Prepared prepare() { return new Prepared(NativeCall.await(stage.prepare(), INTERRUPTED)); }

        /** Releases the draft. */
        @Override public void close() { stage.close(); }
    }

    /** A stage awaiting one commit or stop. See {@link AsyncEstate.Prepared} for operation effects. */
    public static final class Prepared implements AutoCloseable {
        private final AsyncEstate.Prepared prepared;

        private Prepared(AsyncEstate.Prepared prepared) { this.prepared = prepared; }

        /** {@return the stage ID} */
        public String id() { return prepared.id(); }

        /** {@return the ordered outcomes after recording the decision and switching the participants} */
        public List<EstateStageOutcome> commit() { return NativeCall.await(prepared.commit(), INTERRUPTED); }

        /** {@return the journal status after stopping before the decision} */
        public EstateStageStatus stop() { return NativeCall.await(prepared.stop(), INTERRUPTED); }

        /** Releases the handle. Call {@link #stop} to request an abort. */
        @Override public void close() { prepared.close(); }
    }
}

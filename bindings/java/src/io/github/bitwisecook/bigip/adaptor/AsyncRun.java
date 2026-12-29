// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.List;
import java.util.concurrent.Executor;

/**
 * An admitted run with asynchronous waits.
 *
 * <p>{@link #id()} returns the saved ID synchronously. {@link #status()} reads the journal
 * through a {@link BigipFuture}. {@link #outcome()} can contact the device to continue this run.
 * Releasing the handle leaves the journal record in place.
 *
 * <p><a href="../../../../../../bindings/java/docs/errors.html#java-execution-flow">
 * <img src="../../../../../../docs/guides/execution-flow.svg" alt="The journal retains the same run after an uncertain attempt">
 * </a></p>
 *
 * <h2 id="async-run-reopen">Reopen the original run</h2>
 * <p>Use {@link AsyncAdaptor#run(String)} with the same run ID and journal. Cancel a
 * {@link BigipFuture} to end its wait. Use {@link #stop()} to request a safe stop.
 *
 * <p><a href="../../../../../../bindings/java/docs/errors.html#recover-after-a-lost-commit-reply">Run the complete lost-reply fixture</a>.
 * It reports one commit request. The fixture uses the blocking {@link Run} for the same journal operations.
 */
public final class AsyncRun {
    private final NativeMemory handle;
    private final Cleaner.Cleanable cleanable;
    private final Executor executor;
    private final String id;

    AsyncRun(long pointer, Executor executor) {
        handle = new NativeMemory("run", pointer, Native::runFree);
        cleanable = NativeMemory.own(this, handle);
        this.executor = executor;
        id = FromNative.text(handle.use(Native::runId));
    }

    /** {@return the run ID, which {@code adaptor.run} finds from another process} */
    public String id() { return id; }

    /** {@return the status, which it reads from the journal only} */
    public BigipFuture<RunStatus> status() {
        return NativeCall.start(executor, call -> FromNative.status(handle.use(run -> Native.runStatus(run, call))));
    }

    /**
     * Continues the run until it has an outcome or is in doubt. A cancel of the future stops the
     * wait only.
     *
     * @return the outcome
     */
    public BigipFuture<AsyncOutcome> outcome() {
        return NativeCall.start(executor, call -> new AsyncOutcome(handle.use(run -> Native.runOutcome(run, call)),
            executor));
    }

    /** {@return the status after the core stops the run at the next safe point} */
    public BigipFuture<RunStatus> stop() {
        return NativeCall.start(executor, call -> FromNative.status(handle.use(run -> Native.runStop(run, call))));
    }

    /**
     * Returns the temporary files that the AS3 deployment made. It reads only the journal.
     *
     * @return the files, or an empty list while the run has no result
     */
    public BigipFuture<List<TemporaryFile>> temporaryFiles() {
        return NativeCall.start(executor, call -> TemporaryFile.read(FromNative.text(
            handle.use(run -> Native.runTemporaryFiles(run, call)))));
    }

    @Override
    public String toString() { return "AsyncRun[" + id + ']'; }
}

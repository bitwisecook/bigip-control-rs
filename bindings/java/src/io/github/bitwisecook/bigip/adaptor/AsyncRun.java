// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.concurrent.Executor;

/** The async form of {@link Run}: a durable run. A free of this object does not stop the run. */
public final class AsyncRun {
    private final Front.Handle handle;
    private final Cleaner.Cleanable cleanable;
    private final Executor executor;
    private final String id;

    AsyncRun(long pointer, Executor executor) {
        handle = new Front.Handle("run", pointer, Front.Native::runFree);
        cleanable = Front.own(this, handle);
        this.executor = executor;
        id = Front.text(handle.use(Front.Native::runId));
    }

    /** {@return the run ID, which {@code adaptor.run} finds from another process} */
    public String id() { return id; }

    /** {@return the status, which it reads from the journal only} */
    public BigipFuture<RunStatus> status() {
        return Front.start(executor, call -> Front.status(handle.use(run -> Front.Native.runStatus(run, call))));
    }

    /**
     * Continues the run until it has an outcome or is in doubt. A cancel of the future stops the
     * wait only.
     *
     * @return the outcome
     */
    public BigipFuture<AsyncOutcome> outcome() {
        return Front.start(executor, call -> new AsyncOutcome(handle.use(run -> Front.Native.runOutcome(run, call)),
            executor));
    }

    /** {@return the status after the core stops the run at the next safe point} */
    public BigipFuture<RunStatus> stop() {
        return Front.start(executor, call -> Front.status(handle.use(run -> Front.Native.runStop(run, call))));
    }

    @Override
    public String toString() { return "AsyncRun[" + id + ']'; }
}

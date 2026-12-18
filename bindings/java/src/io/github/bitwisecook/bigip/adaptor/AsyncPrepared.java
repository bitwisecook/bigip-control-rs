// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.concurrent.Executor;

/**
 * The async form of {@link Prepared}: a transaction that ran each step before its switch and holds
 * its locks. A commit or a stop uses it up. A second use fails with {@code bigip.prepare.done}.
 * Close it to free the native memory. Without a commit or a stop, its locks expire, and the hold
 * limit aborts the run.
 */
public final class AsyncPrepared implements AutoCloseable {
    private final Front.Handle handle;
    private final Cleaner.Cleanable cleanable;
    private final Executor executor;
    private final AsyncRun run;
    private final Preview preview;

    AsyncPrepared(long pointer, Executor executor) {
        handle = new Front.Handle("prepared transaction", pointer, Front.Native::preparedFree);
        cleanable = Front.own(this, handle);
        this.executor = executor;
        run = new AsyncRun(handle.use(Front.Native::preparedRun), executor);
        preview = Front.preview(handle.use(Front.Native::preparedPreview));
    }

    /** {@return the run. Its status is {@code prepared} until the commit or the stop} */
    public AsyncRun run() { return run; }

    /** {@return the qualified preview that the run prepared} */
    public Preview preview() { return preview; }

    /** {@return the outcome after the switch and a wait} */
    public BigipFuture<AsyncOutcome> commit() {
        return Front.start(executor, call -> new AsyncOutcome(
            handle.use(prepared -> Front.Native.preparedCommit(prepared, call)), executor));
    }

    /** {@return the status after the run aborts before the switch and gives up the locks} */
    public BigipFuture<RunStatus> stop() {
        return Front.start(executor, call -> Front.status(
            handle.use(prepared -> Front.Native.preparedStop(prepared, call))));
    }

    /** Frees the native memory. It does not stop the run. A wait that is in progress ends first. */
    @Override
    public void close() { cleanable.clean(); }

    @Override
    public String toString() { return "AsyncPrepared[" + run.id() + ']'; }
}

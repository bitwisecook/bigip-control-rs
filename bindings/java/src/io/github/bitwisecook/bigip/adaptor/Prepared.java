// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

/**
 * A transaction that ran each step before its switch and holds its locks. A commit or a stop uses
 * it up. A second use fails with {@code bigip.prepare.done}. Close it to free the native memory.
 * Without a commit or a stop, its locks expire, and the hold limit aborts the run.
 */
public final class Prepared implements AutoCloseable {
    private final AsyncPrepared prepared;

    Prepared(AsyncPrepared prepared) { this.prepared = prepared; }

    /** {@return the run. Its status is {@code prepared} until the commit or the stop} */
    public Run run() { return new Run(prepared.run()); }

    /** {@return the qualified preview that the run prepared} */
    public Preview preview() { return prepared.preview(); }

    /** {@return the outcome after the switch and a wait} */
    public Outcome commit() { return new Outcome(NativeCall.await(prepared.commit())); }

    /** {@return the status after the run aborts before the switch and gives up the locks} */
    public RunStatus stop() { return NativeCall.await(prepared.stop()); }

    /** Frees the native memory. It does not stop the run. */
    @Override
    public void close() { prepared.close(); }

    @Override
    public String toString() { return "Prepared[" + prepared.run().id() + ']'; }
}

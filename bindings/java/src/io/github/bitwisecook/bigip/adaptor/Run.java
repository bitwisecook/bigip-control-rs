// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;

/** A durable run. A free of this object does not stop the run. */
public final class Run {
    private final AsyncRun run;

    Run(AsyncRun run) { this.run = run; }

    /** {@return the run ID, which {@link Adaptor#run} finds from another process} */
    public String id() { return run.id(); }

    /** {@return the status, which it reads from the journal only} */
    public RunStatus status() { return NativeCall.await(run.status()); }

    /** {@return the outcome, after the run continues until it has one or is in doubt} */
    public Outcome outcome() { return new Outcome(NativeCall.await(run.outcome())); }

    /** {@return the status after the core stops the run at the next safe point} */
    public RunStatus stop() { return NativeCall.await(run.stop()); }

    /**
     * Returns the temporary files that the AS3 deployment made. It reads only the journal.
     *
     * @return the files, or an empty list while the run has no result
     */
    public List<TemporaryFile> temporaryFiles() { return NativeCall.await(run.temporaryFiles()); }

    @Override
    public String toString() { return "Run[" + id() + ']'; }
}

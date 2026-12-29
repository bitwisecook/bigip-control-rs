// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;

/**
 * Identifies an admitted change. The run can continue after the caller stops waiting.
 *
 * <p>{@link #status()} reads the recorded state from the journal. {@link #outcome()}
 * continues the named run until it has an outcome or reports that it is still in doubt.
 * Use {@link Adaptor#run(String)} with the same ID and journal after a lost reply.
 * A durable journal supports reopening it from another process. {@link #stop()}
 * requests a stop at a safe point.
 *
 * <p>{@link AsyncRun} returns futures for the same operations. A cancelled wait
 * leaves an admitted run available for inspection.
 *
 * <p id="run-recovery-diagram">
 * <a href="../../../../../../bindings/java/docs/errors.html#java-execution-flow">
 * <img src="../../../../../../docs/guides/execution-flow.svg" alt="The journal retains the same run through an uncertain attempt">
 * </a></p>
 *
 * <p><a href="../../../../../../python-api/glossary.html#term-Journal">Journal</a> ·
 * <a href="../../../../../../docs/design/async-calls.html#recovering-an-admitted-run">Same-run recovery contract</a></p>
 *
 * <h2 id="run-recovery-example">Resolve a known run in doubt</h2>
 * <p>The fixture drops the commit reply. The excerpt reopens the existing run and resolves
 * its outcome. <a href="../../../../../../bindings/java/docs/errors.html#recover-after-a-lost-commit-reply">Run the complete Java example</a>.</p>
 *
 * {@snippet file="adaptor/BigipRecoverReply.java" region="recoverNamed"}
 */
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

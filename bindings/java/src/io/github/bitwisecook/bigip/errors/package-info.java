// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * Typed SDK failures. The unchecked {@link BigipException} gives a stable code and delivery evidence.
 *
 * <h2 id="java-errors-same-run">Choose recovery for the recorded run</h2>
 * <p>For an {@link InDoubtException}, keep the run ID from {@link BigipException#run()}.
 * Reopen that ID with {@link io.github.bitwisecook.bigip.adaptor.Adaptor#run(String)} and the
 * same journal. Use {@link io.github.bitwisecook.bigip.adaptor.Run#status()} to read the
 * record and {@link io.github.bitwisecook.bigip.adaptor.Run#outcome()} to continue it.
 * {@link io.github.bitwisecook.bigip.adaptor.Adaptor#recover()} can continue multiple unfinished runs.
 *
 * <p><a href="../../../../../../bindings/java/docs/errors.html#recover-after-a-lost-commit-reply">Run the lost-reply fixture</a> ·
 * <a href="../../../../../../docs/design/errors.html">Error design</a> ·
 * <a href="../../../../../../python-api/glossary.html#term-In-doubt">In doubt</a>
 *
 * <p>Java wait failures use the JDK {@link java.util.concurrent.CancellationException}
 * or {@link java.util.concurrent.TimeoutException}. Check admission and the same journal
 * as described by {@link io.github.bitwisecook.bigip.adaptor.BigipFuture}.
 */
package io.github.bitwisecook.bigip.errors;

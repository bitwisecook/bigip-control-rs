// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

import java.util.Optional;

/**
 * The effect may have been applied. Save the ID from {@link #run()}.
 * Use that ID and the same journal to reopen the
 * <a href="package-summary.html#java-errors-same-run">original run</a>.
 * Read its journal record before continuing it. This failure is non-retryable.
 * The class of the last attempt gives diagnostic evidence.
 *
 * <p>The <a href="../../../../../../bindings/java/docs/errors.html#recover-after-a-lost-commit-reply">
 * lost-reply fixture</a> recovers the original run and reports one commit request.
 */
public final class InDoubtException extends BigipException {
    private static final long serialVersionUID = 1L;

    InDoubtException(Details details) { super(details); }

    /** {@return an opaque reference to the attempt, for a person} */
    public Optional<String> attempt() { return details().attempt(); }

    /** {@return the class of the last try, such as {@code unavailable}} */
    public String lastAttemptClass() { return details().errorClass(); }

    /** {@return the class, the delivery and the code of the last try} */
    public Optional<LastAttempt> lastAttempt() { return details().lastAttempt(); }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

import java.util.Optional;

/**
 * An effect was possibly applied. Keep the run ID, and get {@code run.outcome()} later. Never send
 * the change again. It is never retryable, and the class of the last try does not change its type.
 * It extends no JDK type of a network failure or a timeout, because a program tries those again.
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

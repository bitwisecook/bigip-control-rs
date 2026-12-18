// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.Optional;

/**
 * Some items or participants failed and others succeeded. {@link #outcomes()} gives each item with
 * its error, and each error is also a suppressed exception, for the trace. It is never retryable,
 * and it extends no JDK type of a network failure or a timeout.
 */
public final class PartialException extends BigipException {
    private static final long serialVersionUID = 1L;

    /**
     * One item or participant, with its error if it failed.
     *
     * @param name name of the item, such as the authority of a device
     * @param error its error, or empty if it succeeded
     */
    public record Outcome(String name, Optional<BigipException> error) {
        /** Makes sure that no field is null. */
        public Outcome {
            Objects.requireNonNull(name, "name");
            Objects.requireNonNull(error, "error");
        }
    }

    private final transient List<Outcome> outcomes;

    PartialException(Details details) {
        super(details);
        var outcomes = new ArrayList<Outcome>();
        for (var item : details.outcomes()) {
            var error = item.error().map(BigipException::describe);
            error.ifPresent(this::addSuppressed);
            outcomes.add(new Outcome(item.name(), error));
        }
        this.outcomes = List.copyOf(outcomes);
    }

    /** {@return each item or participant in order, with its error if it failed} */
    public List<Outcome> outcomes() { return outcomes; }
}

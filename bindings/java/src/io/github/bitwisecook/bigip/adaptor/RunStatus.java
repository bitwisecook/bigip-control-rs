// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.errors.BigipException;

/**
 * The status of a run, from the journal.
 *
 * @param id run ID
 * @param state such as {@code admitted}, {@code committed}, {@code satisfied} or {@code in-doubt}
 * @param attempts number of attempts
 * @param cause why the run did not commit or is in doubt, or what a revert did not find
 */
public record RunStatus(String id, String state, long attempts, Optional<BigipException> cause) {
    /** Makes sure that no field is null. */
    public RunStatus {
        Objects.requireNonNull(id, "id");
        Objects.requireNonNull(state, "state");
        Objects.requireNonNull(cause, "cause");
    }
}

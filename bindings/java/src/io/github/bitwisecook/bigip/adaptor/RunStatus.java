// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;

/**
 * The status of a run, from the journal.
 *
 * @param id run ID
 * @param state such as {@code admitted}, {@code committed}, {@code satisfied} or {@code in-doubt}
 * @param attempts number of attempts
 */
public record RunStatus(String id, String state, long attempts) {
    /** Makes sure that no field is null. */
    public RunStatus {
        Objects.requireNonNull(id, "id");
        Objects.requireNonNull(state, "state");
    }
}

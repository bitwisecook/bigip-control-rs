// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

import java.util.Optional;

/** An attempt of a different run committed the same fence. Read the winner. */
public final class LostRaceException extends ConflictException {
    private static final long serialVersionUID = 1L;

    LostRaceException(Details details) { super(details); }

    /** {@return the ID of the run that won} */
    public Optional<String> winner() { return details().winner(); }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Objects;
import io.github.bitwisecook.bigip.errors.BigipException;

/**
 * A preview: the changes, the units and the blockers. It does no I/O.
 *
 * @param digest digest that a stored preview and an approval name
 * @param ready true when nothing blocks the change
 * @param json whole preview as JSON: changes, units, requirements and blockers
 * @param changes each change
 * @param blockers each reason why the change cannot go
 */
public record Preview(String digest, boolean ready, String json, List<Change> changes,
                      List<BigipException> blockers) {
    /** Keeps immutable copies. */
    public Preview {
        Objects.requireNonNull(digest, "digest");
        Objects.requireNonNull(json, "json");
        changes = List.copyOf(changes);
        blockers = List.copyOf(blockers);
    }

    /** {@return the code of each blocker} */
    public List<String> blockerCodes() { return blockers.stream().map(BigipException::code).toList(); }
}

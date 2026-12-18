// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Objects;
import io.github.bitwisecook.bigip.errors.BigipException;

/**
 * A preview: the changes, the units, the blockers and the steps that have no inverse. It does no
 * I/O.
 *
 * @param digest digest that a stored preview and an approval name
 * @param ready true when nothing blocks the change
 * @param json whole preview as JSON: changes, units, requirements and blockers
 * @param changes each change
 * @param blockers each reason why the change cannot go
 * @param irreversible each step that has no inverse, with code {@code bigip.preview.irreversible}
 *     and the reason as its message. The JSON gives the target of each
 */
public record Preview(String digest, boolean ready, String json, List<Change> changes,
                      List<BigipException> blockers, List<BigipException> irreversible) {
    /** Keeps immutable copies. */
    public Preview {
        Objects.requireNonNull(digest, "digest");
        Objects.requireNonNull(json, "json");
        changes = List.copyOf(changes);
        blockers = List.copyOf(blockers);
        irreversible = List.copyOf(irreversible);
    }

    /** {@return the code of each blocker} */
    public List<String> blockerCodes() { return blockers.stream().map(BigipException::code).toList(); }
}

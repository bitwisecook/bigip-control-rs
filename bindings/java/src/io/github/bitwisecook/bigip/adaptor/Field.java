// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;
import java.util.Optional;

/**
 * One field of an observation.
 *
 * @param name catalogue name
 * @param state state of the field
 * @param value the value of a {@link FieldState#KNOWN} field, the text of an
 *     {@link FieldState#OPAQUE} one, or empty
 */
public record Field(String name, FieldState state, Optional<Value> value) {
    /** Makes sure that no field is null. */
    public Field {
        Objects.requireNonNull(name, "name");
        Objects.requireNonNull(state, "state");
        Objects.requireNonNull(value, "value");
    }
}

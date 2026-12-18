// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;

/**
 * The key of an object: its catalogue kind and its full name. {@link Device#key} checks the kind.
 * Two keys with the same kind and name are equal.
 *
 * @param kind catalogue kind, such as {@code ltm/pool}
 * @param name full name, such as {@code /Common/web}
 */
public record Key(String kind, String name) {
    /** Makes sure that no field is null. */
    public Key {
        Objects.requireNonNull(kind, "kind");
        Objects.requireNonNull(name, "name");
    }

    /** {@return the kind and the name, for people} */
    @Override
    public String toString() { return kind + ' ' + name; }
}

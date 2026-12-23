// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;
import java.util.Optional;

/**
 * The key of an object: its catalogue kind and its full name. {@link Device#key} checks the kind,
 * and {@link #part} gives the key of a part. Two keys with the same kind, name and parent are equal.
 *
 * @param kind catalogue kind, such as {@code ltm/pool}
 * @param name full name, such as {@code /Common/web}
 * @param parent key of the object that has the part, or empty for a key of no part
 */
public record Key(String kind, String name, Optional<Key> parent) {
    /** Makes sure that no field is null. */
    public Key {
        Objects.requireNonNull(kind, "kind");
        Objects.requireNonNull(name, "name");
        Objects.requireNonNull(parent, "parent");
    }

    /**
     * Makes a key of no part.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @param name full name, such as {@code /Common/web}
     */
    public Key(String kind, String name) { this(kind, name, Optional.empty()); }

    /**
     * Returns the key of a part, such as a member of a pool. {@code add} and {@code delete} of a
     * transaction take it. No I/O.
     *
     * @param kind catalogue kind of the part, such as {@code ltm/pool/members}
     * @param name name of the part, such as {@code /Common/web1:80}
     * @return the key
     */
    public Key part(String kind, String name) { return new Key(kind, name, Optional.of(this)); }

    /** {@return the kind and the name, for people} */
    @Override
    public String toString() { return kind + ' ' + name; }
}

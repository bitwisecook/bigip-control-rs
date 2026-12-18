// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.Set;

/**
 * A loaded view. It never changes, access does no I/O, and more than one thread can use it.
 *
 * @param authority authority of the device
 * @param objects each object by key, in key order
 * @param differences each field that two drivers of the device give with different values, in key
 *     order, the parts after their object
 */
public record View(String authority, Map<Key, Observation> objects, List<SourceDifference> differences) {
    /** Keeps immutable copies that keep their order. */
    public View {
        Objects.requireNonNull(authority, "authority");
        objects = Collections.unmodifiableMap(new LinkedHashMap<>(objects));
        differences = List.copyOf(differences);
    }

    /**
     * Returns the object of a key.
     *
     * @param key key
     * @return the object, or empty if the view does not have it
     */
    public Optional<Observation> get(Key key) { return Optional.ofNullable(objects.get(key)); }

    /** {@return the keys, in key order} */
    public Set<Key> keys() { return objects.keySet(); }

    /** {@return the number of objects} */
    public int size() { return objects.size(); }
}

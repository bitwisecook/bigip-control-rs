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
 * A loaded view. It never changes, access does no I/O, and more than one thread can use it. A view
 * from a load also keeps the native view for {@link Adoption#expected(View)} and
 * {@link Device#statistics(View, String)}. Two views with the same values are equal.
 */
public final class View {
    private final String authority;
    private final Map<Key, Observation> objects;
    private final List<SourceDifference> differences;
    /** The native view of a load, or null. */
    final NativeMemory handle;

    /**
     * Makes a view with no native view. Adoption and statistics require a view from a load.
     *
     * @param authority authority of the device
     * @param objects each object by key, in key order
     * @param differences each field that two drivers of the device give with different values, in
     *     key order, the parts after their object
     */
    public View(String authority, Map<Key, Observation> objects, List<SourceDifference> differences) {
        this(authority, objects, differences, 0);
    }

    View(String authority, Map<Key, Observation> objects, List<SourceDifference> differences, long pointer) {
        this.authority = Objects.requireNonNull(authority, "authority");
        this.objects = Collections.unmodifiableMap(new LinkedHashMap<>(objects));
        this.differences = List.copyOf(differences);
        handle = pointer == 0 ? null : new NativeMemory("view", pointer, Native::viewFree);
        if (handle != null) NativeMemory.own(this, handle);
    }

    /** {@return the authority of the device} */
    public String authority() { return authority; }

    /** {@return each object by key, in key order} */
    public Map<Key, Observation> objects() { return objects; }

    /**
     * {@return each field that two drivers of the device give with different values, in key order,
     * the parts after their object}
     */
    public List<SourceDifference> differences() { return differences; }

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

    @Override
    public boolean equals(Object other) {
        return other instanceof View view && authority.equals(view.authority) && objects.equals(view.objects)
            && differences.equals(view.differences);
    }

    @Override
    public int hashCode() { return Objects.hash(authority, objects, differences); }

    @Override
    public String toString() {
        return "View[authority=" + authority + ", objects=" + objects + ", differences=" + differences + "]";
    }
}

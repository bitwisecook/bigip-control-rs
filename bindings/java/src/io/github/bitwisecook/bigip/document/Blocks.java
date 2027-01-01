// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import java.util.AbstractMap;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;

/**
 * The objects of a block, by the names that the document gives. It cannot change.
 *
 * @param <T> class of the objects
 */
public final class Blocks<T extends Block> extends AbstractMap<String, T> {
    private final Map<String, T> objects;

    Blocks(Map<String, T> objects) { this.objects = Collections.unmodifiableMap(objects); }

    /**
     * Returns the objects of one class.
     *
     * @param <U> the class
     * @param type the class, such as {@code Tenant.class}
     * @return the objects, in the order of the document
     */
    public <U extends Block> Blocks<U> of(Class<U> type) {
        var found = new LinkedHashMap<String, U>();
        objects.forEach((name, object) -> {
            if (type.isInstance(object)) found.put(name, type.cast(object));
        });
        return new Blocks<>(found);
    }

    @Override public Set<Entry<String, T>> entrySet() { return objects.entrySet(); }
}

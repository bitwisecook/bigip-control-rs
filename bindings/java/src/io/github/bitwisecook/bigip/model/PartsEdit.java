// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import java.util.Objects;

/**
 * The edits of the parts of an object, by name, such as the members of a pool:
 * {@code edit.members().get("/Common/web1:80").setRatio(5)}.
 *
 * @param <E> the edit class of the part
 */
public final class PartsEdit<E extends Edit> {
    /**
     * The constructor of the edit class of a part.
     *
     * @param <E> the edit class
     */
    @FunctionalInterface
    public interface Part<E extends Edit> {
        /**
         * Returns the edit of one part.
         *
         * @param owner edit of the object
         * @param field catalogue name of the parts
         * @param name name of the part
         * @return the edit
         */
        E of(Edit owner, String field, String name);
    }

    private final Edit owner;
    private final String field;
    private final Part<E> part;

    PartsEdit(Edit owner, String field, Part<E> part) {
        this.owner = owner;
        this.field = field;
        this.part = part;
    }

    /**
     * Returns the edit of one part. No I/O.
     *
     * @param name name of the part, such as {@code /Common/web1:80}
     * @return the edit
     */
    public E get(String name) { return part.of(owner, field, Objects.requireNonNull(name, "name")); }
}

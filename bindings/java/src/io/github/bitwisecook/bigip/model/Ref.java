// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.util.Objects;
import io.github.bitwisecook.bigip.adaptor.Key;

/**
 * The name of an object of one kind. It needs no view, so it can name an object that a program did
 * not read, or that does not exist yet.
 *
 * <pre>{@code
 * edit.setDefaultPool(Ref.to(Pool.class, "/Shop/web"));
 * }</pre>
 *
 * @param <T> the class of the object
 * @param ref the key
 */
public record Ref<T extends BigipObject>(Key ref) implements Named<T> {
    /** Makes sure that the key is not null. */
    public Ref { Objects.requireNonNull(ref, "ref"); }

    /**
     * Names an object.
     *
     * @param <T> the class
     * @param type class of the object
     * @param name full name, such as {@code /Shop/web}
     * @return the name with its kind
     */
    public static <T extends TypedObject> Ref<T> to(Class<T> type, String name) {
        return new Ref<>(new Key(Kinds.of(type), name));
    }

    /** {@return the kind and the name, for people} */
    @Override
    public String toString() { return ref.toString(); }
}

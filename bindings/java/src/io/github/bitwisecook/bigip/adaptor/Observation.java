// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.OptionalLong;

/**
 * The facts about one object from one source. It never changes, and access does no I/O.
 *
 * @param key key of the object
 * @param source source of the facts, such as {@code rest} or {@code archive}
 * @param presence whether the object exists
 * @param revision revision of the object, if the source gives one
 * @param fields each field by catalogue name, in name order
 * @param parts each part by name, such as the members of a pool, in order
 */
public record Observation(Key key, String source, Presence presence, OptionalLong revision,
                          Map<String, Field> fields, Map<String, Observation> parts) {
    /** Keeps immutable copies that keep their order. */
    public Observation {
        Objects.requireNonNull(key, "key");
        Objects.requireNonNull(source, "source");
        Objects.requireNonNull(presence, "presence");
        Objects.requireNonNull(revision, "revision");
        fields = Collections.unmodifiableMap(new LinkedHashMap<>(fields));
        parts = Collections.unmodifiableMap(new LinkedHashMap<>(parts));
    }

    /**
     * Returns a field.
     *
     * @param name catalogue name
     * @return the field, or empty if the source did not give it
     */
    public Optional<Field> field(String name) { return Optional.ofNullable(fields.get(name)); }

    /**
     * Returns the value of a known field.
     *
     * @param name catalogue name
     * @return the value, or empty if the field is not known
     */
    public Optional<Value> value(String name) {
        return field(name).filter(field -> field.state() == FieldState.KNOWN).flatMap(Field::value);
    }

    /**
     * Returns a part.
     *
     * @param name name of the part, such as {@code /Common/web1:80}
     * @return the part, or empty
     */
    public Optional<Observation> part(String name) { return Optional.ofNullable(parts.get(name)); }
}

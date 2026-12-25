// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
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
 * @param revision revision of the object, if the source gives one. It is an unsigned number:
 *     {@link Long#toUnsignedString(long)} shows it
 * @param fields each field by catalogue name, in name order
 * @param parts each part by name, such as the members of a pool, in order
 * @param blocks the nested blocks of each field, in the order of the source, such as the
 *     {@code explicit-proxy} of an HTTP profile. A field with one block gives at most one
 * @param sources the driver of each field that another driver of the device gave, because the
 *     driver of {@code source} does not give it
 * @param differences each field that another driver gives with a different value: the driver and
 *     its value. The field keeps the value of the first driver in the order of the drivers
 */
public record Observation(Key key, String source, Presence presence, OptionalLong revision,
                          Map<String, Field> fields, Map<String, Observation> parts,
                          Map<String, List<Observation>> blocks,
                          Map<String, String> sources, Map<String, List<SourceDifference.Other>> differences) {
    /** Keeps immutable copies that keep their order. */
    public Observation {
        Objects.requireNonNull(key, "key");
        Objects.requireNonNull(source, "source");
        Objects.requireNonNull(presence, "presence");
        Objects.requireNonNull(revision, "revision");
        fields = Collections.unmodifiableMap(new LinkedHashMap<>(fields));
        parts = Collections.unmodifiableMap(new LinkedHashMap<>(parts));
        var nested = new LinkedHashMap<String, List<Observation>>();
        blocks.forEach((name, list) -> nested.put(name, List.copyOf(list)));
        blocks = Collections.unmodifiableMap(nested);
        sources = Collections.unmodifiableMap(new LinkedHashMap<>(sources));
        var copy = new LinkedHashMap<String, List<SourceDifference.Other>>();
        differences.forEach((name, others) -> copy.put(name, List.copyOf(others)));
        differences = Collections.unmodifiableMap(copy);
    }

    /**
     * Returns the driver that gave a field.
     *
     * @param name catalogue name
     * @return the driver, such as {@code tmsh}: {@code source}, or another driver of the device
     *     when the first does not give the field
     */
    public String sourceOf(String name) { return sources.getOrDefault(name, source); }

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

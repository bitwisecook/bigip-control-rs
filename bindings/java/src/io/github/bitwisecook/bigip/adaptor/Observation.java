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
 * @param sources the driver of each field that another driver of the device gave, because the
 *     driver of {@code source} does not give it
 * @param differences each field that another driver gives with a different value: the driver and
 *     its value. The field keeps the value of the first driver in the order of the drivers
 * @param classification class established by the observation, independent of the displayed fields
 */
public record Observation(Key key, String source, Presence presence, OptionalLong revision,
                          Map<String, Field> fields, Map<String, Observation> parts,
                          Map<String, String> sources, Map<String, List<SourceDifference.Other>> differences,
                          ObjectClassification classification) {
    /** Keeps immutable copies that keep their order. */
    public Observation {
        Objects.requireNonNull(key, "key");
        Objects.requireNonNull(source, "source");
        Objects.requireNonNull(presence, "presence");
        Objects.requireNonNull(revision, "revision");
        Objects.requireNonNull(classification, "classification");
        fields = Collections.unmodifiableMap(new LinkedHashMap<>(fields));
        parts = Collections.unmodifiableMap(new LinkedHashMap<>(parts));
        sources = Collections.unmodifiableMap(new LinkedHashMap<>(sources));
        var copy = new LinkedHashMap<String, List<SourceDifference.Other>>();
        differences.forEach((name, others) -> copy.put(name, List.copyOf(others)));
        differences = Collections.unmodifiableMap(copy);
    }

    /**
     * Creates an observation without classification evidence.
     *
     * @param key object key
     * @param source observation source
     * @param presence whether the object exists
     * @param revision unsigned revision, if supplied
     * @param fields observed fields
     * @param parts observed parts
     * @param sources sources of individual fields
     * @param differences disagreements between sources
     */
    public Observation(Key key, String source, Presence presence, OptionalLong revision,
                       Map<String, Field> fields, Map<String, Observation> parts,
                       Map<String, String> sources, Map<String, List<SourceDifference.Other>> differences) {
        this(key, source, presence, revision, fields, parts, sources, differences, ObjectClassification.Unknown.INSTANCE);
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

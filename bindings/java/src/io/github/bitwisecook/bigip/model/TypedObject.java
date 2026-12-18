// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.OptionalLong;
import java.util.Set;
import java.util.function.Function;
import io.github.bitwisecook.bigip.adaptor.Field;
import io.github.bitwisecook.bigip.adaptor.FieldState;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.Observation;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.errors.BigipException;

/**
 * The base of the generated read classes. {@code bigip-control-generate java} writes one package
 * for each module of the catalogue, such as {@code io.github.bitwisecook.bigip.model.ltm}, with a
 * class that reads each kind:
 *
 * <pre>{@code
 * var pool = new Pool(view.get(device.key(Pool.KIND, "/Common/web")).orElseThrow());
 * pool.loadBalancingMode();                  // Optional<String>: empty when it is not set
 * pool.members().get("/Common/web1:80").ratio();   // OptionalLong
 * }</pre>
 *
 * <p>A getter gives an empty {@code Optional} when the field is not set or is null. A field that
 * the load did not read throws {@link io.github.bitwisecook.bigip.errors.NotLoadedException}, so
 * an absent value never looks empty. An object does no I/O, and more than one thread can use it.
 */
public abstract class TypedObject implements BigipObject {
    private static final Set<String> TRUE = Set.of("true", "yes", "enabled", "enable");

    private final String kind;
    private final Access access;
    private final Observation observation;

    /**
     * Reads an observation of one kind.
     *
     * @param kind kind of the class
     * @param access access of the kind
     * @param observation observation of an object of that kind
     * @throws IllegalArgumentException if the observation has another kind
     */
    protected TypedObject(String kind, Access access, Observation observation) {
        Objects.requireNonNull(observation, "observation");
        if (!observation.key().kind().equals(kind)) {
            throw new IllegalArgumentException(getClass().getSimpleName() + " reads " + kind + ", not "
                + observation.key().kind());
        }
        this.kind = kind;
        this.access = access;
        this.observation = observation;
    }

    @Override public final String kind() { return kind; }

    @Override public final Access access() { return access; }

    @Override public final Key key() { return observation.key(); }

    @Override public final String name() { return observation.key().name(); }

    @Override public final Observation observation() { return observation; }

    @Override
    public final FieldState fieldState(String field) {
        return observation.field(field).map(Field::state).orElse(FieldState.UNREAD);
    }

    /**
     * Returns each object of a kind in a view. Each generated class has {@code allIn(View)}.
     *
     * @param <T> the class
     * @param view view
     * @param kind kind
     * @param read constructor of the class
     * @return each object by its full name, in key order
     */
    protected static <T extends TypedObject> Map<String, T> all(View view, String kind,
                                                               Function<Observation, T> read) {
        var found = new LinkedHashMap<String, T>();
        for (var entry : view.objects().entrySet()) {
            if (entry.getKey().kind().equals(kind)) found.put(entry.getKey().name(), read.apply(entry.getValue()));
        }
        return Collections.unmodifiableMap(found);
    }

    /** The value of a known field, empty for a null or unset one, or the not-loaded error. */
    private Optional<Value> known(String id) {
        var field = observation.field(id);
        var state = field.map(Field::state).orElse(FieldState.UNREAD);
        return switch (state) {
            case KNOWN -> field.flatMap(Field::value);
            case NULL, UNSET -> Optional.empty();
            case UNREAD -> throw notLoaded(id, "the load did not read it");
            case OPAQUE -> throw notLoaded(id, "its value is opaque");
        };
    }

    private RuntimeException notLoaded(String id, String why) {
        var message = kind + " " + id + ": " + why + "; load it with device.load";
        var record = "{\"kind\":\"error\",\"code\":\"bigip.view.not-loaded\",\"class\":\"invalid\",\"message\":"
            + quote(message) + ",\"retry\":\"refresh\",\"delivery\":\"not-sent\",\"retryable\":false}";
        return BigipException.describe(new BigipException.Details("error", "bigip.view.not-loaded", "invalid",
            message, "refresh", "not-sent", false, Optional.empty(), Optional.empty(), Optional.empty(),
            OptionalInt.empty(), record));
    }

    private static String quote(String text) {
        var out = new StringBuilder("\"");
        for (char c : text.toCharArray()) {
            switch (c) {
                case '"' -> out.append("\\\"");
                case '\\' -> out.append("\\\\");
                default -> {
                    if (c < 0x20) out.append(String.format("\\u%04x", (int) c));
                    else out.append(c);
                }
            }
        }
        return out.append('"').toString();
    }

    /**
     * Reads a field as text.
     *
     * @param id catalogue name
     * @return the text, or empty
     */
    protected final Optional<String> readText(String id) { return known(id).map(Value::toString); }

    /**
     * Reads a field as a whole number.
     *
     * @param id catalogue name
     * @return the number, or empty
     */
    protected final OptionalLong readInteger(String id) {
        var value = known(id);
        if (value.isEmpty()) return OptionalLong.empty();
        return switch (value.get()) {
            case Value.Number number -> OptionalLong.of(number.value());
            case Value.Flag flag -> OptionalLong.of(flag.value() ? 1 : 0);
            case Value other -> OptionalLong.of(Long.parseLong(other.toString().trim()));
        };
    }

    /**
     * Reads a flag.
     *
     * @param id catalogue name
     * @return the flag, or empty
     */
    protected final Optional<Boolean> readFlag(String id) {
        return known(id).map(value -> value instanceof Value.Flag flag
            ? flag.value() : TRUE.contains(value.toString().toLowerCase(Locale.ROOT)));
    }

    /**
     * Reads an address or an endpoint, as {@link Endpoint#parse} reads it.
     *
     * @param id catalogue name
     * @return the endpoint, or empty
     */
    protected final Optional<Endpoint> readEndpoint(String id) {
        return known(id).map(value -> Endpoint.parse(value.toString()));
    }

    /**
     * Reads the names of a list of links.
     *
     * @param id catalogue name
     * @return the names, in order, or empty
     */
    protected final Optional<List<String>> readNames(String id) {
        return known(id).map(value -> {
            if (value instanceof Value.Items items) return items.items().stream().map(Value::toString).toList();
            var text = value.toString();
            return text.isEmpty() || text.equals("none") ? List.<String>of() : List.of(text);
        });
    }

    /**
     * Reads the parts of a kind, such as the members of a pool.
     *
     * @param <P> the class of the part
     * @param kind kind of the part
     * @param read constructor of the class of the part
     * @return each part by its name, in order
     */
    protected final <P extends TypedObject> Map<String, P> readParts(String kind, Function<Observation, P> read) {
        var found = new LinkedHashMap<String, P>();
        for (var entry : observation.parts().entrySet()) {
            if (entry.getValue().key().kind().equals(kind)) found.put(entry.getKey(), read.apply(entry.getValue()));
        }
        return Collections.unmodifiableMap(found);
    }

    /** {@return true for an object of the same class with the same key} */
    @Override
    public final boolean equals(Object other) {
        return other instanceof TypedObject that && that.getClass() == getClass() && that.key().equals(key());
    }

    @Override
    public final int hashCode() { return Objects.hash(getClass(), key()); }

    /** {@return the class and the name, for people} */
    @Override
    public String toString() { return getClass().getSimpleName() + "[" + kind + " " + name() + "]"; }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.model.Network;
import io.github.bitwisecook.bigip.model.ValueOrText;
import io.github.bitwisecook.bigip.model.Word;
import java.time.Instant;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * The form of a value, for the generated classes.
 *
 * @param <T> class of the value
 */
public final class Form<T> {
    private interface Reader<T> {
        /** Gives null for a value of another form. */
        T read(Block owner, String id, Object value);
    }

    /** A text. */
    public static final Form<String> TEXT = of(String.class);
    /** An integer. */
    public static final Form<Long> INTEGER = of(Long.class);
    /** A number. */
    public static final Form<Double> NUMBER = of((owner, id, value) -> value instanceof Number number ? number.doubleValue() : null);
    /** A flag. */
    public static final Form<Boolean> FLAG = of(Boolean.class);
    /** An address with an optional length. */
    public static final Form<Network> NETWORK = of(Network.class);
    /** A date and a time. */
    public static final Form<Instant> TIME = of(Instant.class);
    /** A value of one of some types. */
    public static final Form<Object> ANY = of(Object.class);

    private final Reader<T> reader;

    private Form(Reader<T> reader) { this.reader = reader; }

    private static <T> Form<T> of(Reader<T> reader) { return new Form<>(reader); }

    private static <T> Form<T> of(Class<T> type) {
        return of((owner, id, value) -> type.isInstance(value) ? type.cast(value) : null);
    }

    /**
     * A block.
     *
     * @param <T> class of the block
     * @param type class of the block
     * @return the form
     */
    public static <T extends Block> Form<T> block(Class<T> type) { return of(type); }

    /**
     * A link.
     *
     * @param <T> class of the block that it leads to
     * @param type class of the block
     * @return the form
     */
    public static <T extends Block> Form<Reference<T>> reference(Class<T> type) {
        return of((owner, id, value) -> switch (value) {
            case Block block -> type.isInstance(block) ? new Reference.To<>(type.cast(block)) : null;
            case DeviceLink link -> new Reference.Device<>(link);
            case String word -> new Reference.Text<>(word);
            default -> new Reference.Json<>(value);
        });
    }

    /**
     * A word of a set that can have others.
     *
     * @param <W> the words
     * @param words each word that the types have
     * @return the form
     */
    public static <W extends Word> Form<ValueOrText<W>> word(W[] words) {
        return of((owner, id, value) -> {
            if (!(value instanceof String text)) return null;
            for (var word : words) if (word.text().equals(text)) return ValueOrText.of(word);
            return ValueOrText.text(text);
        });
    }

    /**
     * A list.
     *
     * @param <T> class of an item
     * @param each form of an item
     * @return the form
     */
    public static <T> Form<List<T>> list(Form<T> each) {
        return of((owner, id, value) -> value instanceof List<?> items
            ? items.stream().map(item -> each.checked(owner, id, item)).toList() : null);
    }

    /**
     * A map from a name that the document gives.
     *
     * @param <T> class of a value
     * @param each form of a value
     * @return the form
     */
    public static <T> Form<Map<String, T>> map(Form<T> each) {
        return of((owner, id, value) -> {
            if (!(value instanceof Map<?, ?> entries)) return null;
            var found = new LinkedHashMap<String, T>();
            entries.forEach((name, item) -> found.put((String) name, each.checked(owner, id, item)));
            return Collections.unmodifiableMap(found);
        });
    }

    /** The value of the library in this form, or null for a value that the document sets to nothing. */
    T take(Block owner, String id, Object raw) {
        var value = owner.node().source.value(raw);
        return value == null ? null : checked(owner, id, value);
    }

    private T checked(Block owner, String id, Object value) {
        var found = value == null ? null : reader.read(owner, id, value);
        if (found == null) {
            throw InvalidException.of("bigip.document.type", owner.node() + ": " + id + " has another type");
        }
        return found;
    }
}

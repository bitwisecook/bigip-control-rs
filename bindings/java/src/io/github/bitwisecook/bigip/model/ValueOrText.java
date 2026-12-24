// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.util.Objects;
import java.util.function.Function;

/**
 * A value, or a text that is not such a value: {@code ALL} between networks, or a word that this
 * version does not know.
 *
 * <pre>{@code
 * for (var entry : sshd.allow().orElseThrow()) {
 *     switch (entry) {
 *         case ValueOrText.Value(Network network) -> ...
 *         case ValueOrText.Text(String text) -> ...
 *     }
 * }
 * }</pre>
 *
 * @param <T> the class of the value
 */
public sealed interface ValueOrText<T> {
    /**
     * A value.
     *
     * @param <T> the class of the value
     * @param value the value
     */
    record Value<T>(T value) implements ValueOrText<T> {
        /** Makes sure that the value is not null. */
        public Value { Objects.requireNonNull(value, "value"); }

        @Override public String toString() { return value instanceof Word word ? word.text() : value.toString(); }
    }

    /**
     * A text.
     *
     * @param <T> the class of a value
     * @param text the text
     */
    record Text<T>(String text) implements ValueOrText<T> {
        /** Makes sure that the text is not null. */
        public Text { Objects.requireNonNull(text, "text"); }

        @Override public String toString() { return text; }
    }

    /**
     * Returns a value.
     *
     * @param <T> the class of the value
     * @param value the value
     * @return the value
     */
    static <T> ValueOrText<T> of(T value) { return new Value<>(value); }

    /**
     * Returns a text in place of a value.
     *
     * @param <T> the class of a value
     * @param text the text
     * @return the text
     */
    static <T> ValueOrText<T> text(String text) { return new Text<>(text); }

    /**
     * Reads a text.
     *
     * @param <T> the class of the value
     * @param text the text
     * @param parse function that reads a value, such as {@code Network::parse}
     * @return the value, or the text if the function refuses it with {@link IllegalArgumentException}
     */
    static <T> ValueOrText<T> parse(String text, Function<String, T> parse) {
        try {
            return of(parse.apply(text));
        } catch (IllegalArgumentException wrong) {
            return text(text);
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.util.Objects;

/**
 * A whole number, or a word in its place, such as {@code indefinite}.
 *
 * <pre>{@code
 * switch (profile.idleTimeout().orElseThrow()) {
 *     case NumberOrWord.Number(long seconds) -> ...
 *     case NumberOrWord.Text(String word) -> ...
 * }
 * }</pre>
 */
public sealed interface NumberOrWord {
    /**
     * A whole number.
     *
     * @param value the number
     */
    record Number(long value) implements NumberOrWord {
        @Override public String toString() { return Long.toString(value); }
    }

    /**
     * A word.
     *
     * @param word the word
     */
    record Text(String word) implements NumberOrWord {
        /** Makes sure that the word is not null. */
        public Text { Objects.requireNonNull(word, "word"); }

        @Override public String toString() { return word; }
    }

    /**
     * Returns a number.
     *
     * @param value the number
     * @return the value
     */
    static NumberOrWord of(long value) { return new Number(value); }

    /**
     * Reads a text.
     *
     * @param text the text
     * @return the number, or the word if the text is not a number
     */
    static NumberOrWord parse(String text) {
        try {
            return of(Long.parseLong(text));
        } catch (NumberFormatException word) {
            return of(text);
        }
    }

    /**
     * Returns a word.
     *
     * @param word the word
     * @return the value
     */
    static NumberOrWord of(String word) { return new Text(word); }
}

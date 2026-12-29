// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.util.Objects;

/**
 * A link to an object, or a word in its place, such as {@code automap}.
 *
 * @param <T> the class of the object
 */
public sealed interface LinkOrWord<T extends BigipObject> {
    /**
     * A link to an object.
     *
     * @param <T> the class of the object
     * @param link the link
     */
    record To<T extends BigipObject>(Link<T> link) implements LinkOrWord<T> {
        /** Makes sure that the link is not null. */
        public To { Objects.requireNonNull(link, "link"); }

        @Override public String toString() { return link.toString(); }
    }

    /**
     * A word.
     *
     * @param <T> the class of the object
     * @param word the word
     */
    record Text<T extends BigipObject>(String word) implements LinkOrWord<T> {
        /** Makes sure that the word is not null. */
        public Text { Objects.requireNonNull(word, "word"); }

        @Override public String toString() { return word; }
    }
}

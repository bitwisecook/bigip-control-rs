// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Objects;

/**
 * A value of a field. A view gives one, and an edit takes one. An address and an endpoint are text
 * as the device writes them.
 */
public sealed interface Value extends Desired
    permits Value.Text, Value.Number, Value.Flag, Value.Address, Value.Endpoint, Value.Items {
    /**
     * Text.
     *
     * @param text the text
     */
    record Text(String text) implements Value {
        /** Makes sure that the text is not null. */
        public Text { Objects.requireNonNull(text, "text"); }

        @Override public String toString() { return text; }
    }

    /**
     * A whole number.
     *
     * @param value the number
     */
    record Number(long value) implements Value {
        @Override public String toString() { return Long.toString(value); }
    }

    /**
     * A flag.
     *
     * @param value the flag
     */
    record Flag(boolean value) implements Value {
        @Override public String toString() { return Boolean.toString(value); }
    }

    /**
     * An address, as the device writes it.
     *
     * @param text the address, such as {@code 10.0.0.1%2}
     */
    record Address(String text) implements Value {
        /** Makes sure that the text is not null. */
        public Address { Objects.requireNonNull(text, "text"); }

        @Override public String toString() { return text; }
    }

    /**
     * An endpoint, as the device writes it. {@link io.github.bitwisecook.bigip.model.Endpoint#parse}
     * reads it.
     *
     * @param text the endpoint, such as {@code /Common/10.0.0.1:443}
     */
    record Endpoint(String text) implements Value {
        /** Makes sure that the text is not null. */
        public Endpoint { Objects.requireNonNull(text, "text"); }

        @Override public String toString() { return text; }
    }

    /**
     * A list of values, such as the names of the members of a pool.
     *
     * @param items the items, which are never null
     * @param text the list as text
     */
    record Items(List<Value> items, String text) implements Value {
        /** Keeps an immutable copy of the items. */
        public Items {
            items = List.copyOf(items);
            Objects.requireNonNull(text, "text");
        }

        @Override public String toString() { return text; }
    }

    /**
     * Returns text.
     *
     * @param text the text
     * @return the value
     */
    static Value of(String text) { return new Text(text); }

    /**
     * Returns a whole number.
     *
     * @param value the number
     * @return the value
     */
    static Value of(long value) { return new Number(value); }

    /**
     * Returns a flag.
     *
     * @param value the flag
     * @return the value
     */
    static Value of(boolean value) { return new Flag(value); }

    /**
     * Returns a list.
     *
     * @param items the items
     * @return the value
     */
    static Value list(List<? extends Value> items) {
        var copy = List.<Value>copyOf(items);
        return new Items(copy, copy.toString());
    }
}

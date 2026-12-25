// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.math.BigInteger;
import java.util.Objects;

/**
 * The value of a database variable in its own type.
 *
 * <pre>{@code
 * switch (variable.typedValue().orElseThrow()) {
 *     case VariableValue.Flag(boolean on) -> ...
 *     case VariableValue.Number(BigInteger number) -> ...
 *     case VariableValue.Ip(Address address) -> ...
 *     case VariableValue.Text(String text) -> ...
 *     case VariableValue.OutsideRange(String text) -> ...
 * }
 * }</pre>
 */
public sealed interface VariableValue {
    /**
     * One of two opposite words, such as {@code enable} and {@code disable}.
     *
     * @param value true for a word such as {@code enable}
     */
    record Flag(boolean value) implements VariableValue {
        @Override public String toString() { return Boolean.toString(value); }
    }

    /**
     * A whole number, up to 2<sup>64</sup> - 1.
     *
     * @param value the number
     */
    record Number(BigInteger value) implements VariableValue {
        /** Makes sure that the number is not null. */
        public Number { Objects.requireNonNull(value, "value"); }

        /**
         * Makes a number.
         *
         * @param value the number
         */
        public Number(long value) { this(BigInteger.valueOf(value)); }

        @Override public String toString() { return value.toString(); }
    }

    /**
     * An address with its route domain.
     *
     * @param address the address
     */
    record Ip(Address address) implements VariableValue {
        /** Makes sure that the address is not null. */
        public Ip { Objects.requireNonNull(address, "address"); }

        @Override public String toString() { return address.toString(); }
    }

    /**
     * A word, ports or other text.
     *
     * @param text the text
     */
    record Text(String text) implements VariableValue {
        /** Makes sure that the text is not null. */
        public Text { Objects.requireNonNull(text, "text"); }

        @Override public String toString() { return text; }
    }

    /**
     * A value that the device has and that its range does not permit.
     *
     * @param text the text of the device
     */
    record OutsideRange(String text) implements VariableValue {
        /** Makes sure that the text is not null. */
        public OutsideRange { Objects.requireNonNull(text, "text"); }

        @Override public String toString() { return text; }
    }
}

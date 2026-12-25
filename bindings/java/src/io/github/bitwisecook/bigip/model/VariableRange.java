// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.math.BigInteger;
import java.util.List;
import java.util.Objects;
import java.util.Optional;

/**
 * The values that the device permits for a database variable.
 *
 * @param type type of the range
 * @param words the words, in the order of the device, for {@link Type#WORDS}
 * @param min smallest number, or smallest number of characters of a text, or empty for no limit
 * @param max largest number, or largest number of characters of a text, or empty for no limit
 * @param text the range as text, for a person
 */
public record VariableRange(Type type, List<String> words, Optional<BigInteger> min, Optional<BigInteger> max,
                            String text) {
    /** The types of a range, in the order of {@code bigip/control.h}. */
    public enum Type {
        /** A range that the library does not know. */
        OTHER,
        /** One of some words. */
        WORDS,
        /** A whole number. */
        INTEGER,
        /** Text. */
        TEXT,
        /** An address. */
        ADDRESS,
        /** Ports. */
        PORTS
    }

    /** Copies the words, and makes sure that no value is null. */
    public VariableRange {
        Objects.requireNonNull(type, "type");
        words = List.copyOf(words);
        Objects.requireNonNull(min, "min");
        Objects.requireNonNull(max, "max");
        Objects.requireNonNull(text, "text");
    }
}

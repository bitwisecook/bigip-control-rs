// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

/**
 * The desired value of a field, for {@code add} and {@code converge}: a {@link Value}, a
 * {@link Pending} value, or an explicit null.
 */
public sealed interface Desired permits Value, Pending, Desired.Null {
    /** An explicit null. In a converge, it clears the field. */
    record Null() implements Desired {}

    /** {@return an explicit null} */
    static Desired none() { return new Null(); }

    /**
     * Returns a value that another resource gives later.
     *
     * @param source the resource that gives it, for people
     * @return the pending value
     */
    static Desired pending(String source) { return new Pending(source); }
}

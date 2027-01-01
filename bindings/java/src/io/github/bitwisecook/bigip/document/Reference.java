// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import io.github.bitwisecook.bigip.errors.InvalidException;

/**
 * A link of a document.
 *
 * <pre>{@code
 * switch (service.pool().orElseThrow()) {
 *     case Reference.To(Pool pool) -> ...
 *     case Reference.Device(DeviceLink link) -> ...
 *     case Reference.Text(String word) -> ...
 *     case Reference.Json(Object value) -> ...
 * }
 * }</pre>
 *
 * @param <T> class of the block
 */
public sealed interface Reference<T extends Block> {
    /**
     * Returns the block at the end of the link.
     *
     * @return the block
     * @throws InvalidException if the link leads to an object of the device or to a word
     */
    default T block() {
        throw InvalidException.of("bigip.document.type", "the link does not lead to a block of the document");
    }

    /**
     * A link to a block of the document.
     *
     * @param <T> class of the block
     * @param block the block
     */
    record To<T extends Block>(T block) implements Reference<T> {
        @Override public String toString() { return block.node().toString(); }
    }

    /**
     * A link to an object of the device.
     *
     * @param <T> class of a block
     * @param link the object
     */
    record Device<T extends Block>(DeviceLink link) implements Reference<T> {
        @Override public String toString() { return link.toString(); }
    }

    /**
     * A word in the place of a link, such as {@code auto}.
     *
     * @param <T> class of a block
     * @param word the word
     */
    record Text<T extends Block>(String word) implements Reference<T> {
        @Override public String toString() { return word; }
    }

    /**
     * A value that is no block, for a link to any value of the document. Its text shows no value.
     *
     * @param <T> class of a block
     * @param value a {@code Map}, a {@code List}, a {@code Long}, a {@code Double} or a {@code Boolean}
     */
    record Json<T extends Block>(Object value) implements Reference<T> {
        @Override public String toString() { return "a value of the document"; }
    }
}

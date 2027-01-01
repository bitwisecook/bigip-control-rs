// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import io.github.bitwisecook.bigip.errors.InvalidException;

/** The base of the generated class of an engine. */
public abstract class Engine {
    private final String name;

    /**
     * Makes the engine.
     *
     * @param name name of the engine, such as {@code as3}
     */
    protected Engine(String name) { this.name = name; }

    /**
     * Makes the block of a class.
     *
     * @param id ID of the class, such as {@code Monitor:http}
     * @param node place of the block
     * @return the block, or null if the types do not have the class
     */
    protected abstract Block block(String id, Node node);

    /**
     * Reads a whole document.
     *
     * @param <R> class of the document
     * @param json text of the document
     * @param type class of the document
     * @return the document
     */
    protected final <R> Document<R> read(String json, Class<R> type) { return read(json, null, type); }

    /**
     * Reads one block that is not in a whole document.
     *
     * @param <T> class of the block
     * @param json text of the block
     * @param type class of the block
     * @return the document with the block
     */
    protected final <T extends Block> Document<T> readBlock(String json, Class<T> type) {
        final String id;
        try {
            id = (String) type.getDeclaredField("CLASS_ID").get(null);
        } catch (ReflectiveOperationException none) {
            throw new IllegalArgumentException(type + " is not a class of a document", none);
        }
        if (!type.getPackageName().equals(getClass().getPackageName())) {
            throw new IllegalArgumentException(type + " is not a class of the documents of " + name);
        }
        // The library selects the variant from the words of the block.
        return read(json, id.split(":", 2)[0], type);
    }

    private <R> Document<R> read(String json, String id, Class<R> type) {
        var source = new Source(this, name, id, json);
        var root = source.root();
        if (!type.isInstance(root)) {
            throw InvalidException.of("bigip.document.type", "the document is not a " + type.getSimpleName());
        }
        return new Document<>(source, type.cast(root));
    }
}

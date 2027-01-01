// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import java.util.List;
import java.util.Optional;

/**
 * A document, with its objects, its links and its check. It cannot change.
 *
 * @param <R> class of the whole document
 */
public final class Document<R> {
    private final Source source;
    private final R root;

    Document(Source source, R root) {
        this.source = source;
        this.root = root;
    }

    /** {@return the engine, such as {@code as3}} */
    public String engine() { return source.engine; }

    /** {@return the version of the engine that the types are from} */
    public String version() { return source.version; }

    /** {@return what does not follow the types} */
    public List<Finding> findings() { return source.findings; }

    /** {@return the whole document} */
    public R root() { return root; }

    /**
     * Returns each block of one class, at any depth.
     *
     * @param <T> the class
     * @param type the class, such as {@code ServiceHttps.class}
     * @return the blocks, in the order of the document
     */
    public <T extends Block> List<T> all(Class<T> type) {
        return source.paths().stream().map(source::block).filter(type::isInstance).map(type::cast).toList();
    }

    /**
     * Returns the block at a JSON pointer.
     *
     * @param pointer such as {@code /web/app/pool}. An empty text is the whole document
     * @return the block, or empty if the document has no block there
     * @throws IllegalArgumentException if the text is not a JSON pointer
     */
    public Optional<Block> at(String pointer) {
        if (!pointer.isEmpty() && !pointer.startsWith("/")) {
            throw new IllegalArgumentException("A JSON pointer starts with /");
        }
        return source.paths().contains(pointer) ? Optional.of(source.block(pointer)) : Optional.empty();
    }

    /** {@return the JSON of the document, with its secrets} */
    public String json() { return source.text; }

    /** It shows no value of the document. */
    @Override
    public String toString() { return engine() + " " + version() + ": " + source.paths().size() + " blocks"; }
}

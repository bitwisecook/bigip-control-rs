// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import io.github.bitwisecook.bigip.adaptor.DocumentObjects;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.model.BigipObject;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalDouble;
import java.util.OptionalLong;

/** A block of a document. It cannot change. */
public abstract class Block {
    private final Node node;

    /**
     * Makes the block of a place.
     *
     * @param node place in the document
     */
    protected Block(Node node) { this.node = node; }

    /** {@return the place: the path, the JSON and the users of the block} */
    public final Node node() { return node; }

    /** It shows no value of the document. */
    @Override public final String toString() { return getClass().getSimpleName() + "(" + node + ")"; }

    /**
     * Reads a property.
     *
     * @param <T> class of the value
     * @param id name in the document
     * @param form form of the value
     * @return the value, or empty if it is not set and has no default
     */
    protected final <T> Optional<T> read(String id, Form<T> form) {
        return Optional.ofNullable(node.values.get(id)).flatMap(value -> Optional.ofNullable(form.take(this, id, value)));
    }

    /**
     * Reads a property that always has a value.
     *
     * @param <T> class of the value
     * @param id name in the document
     * @param form form of the value
     * @return the value
     */
    protected final <T> T need(String id, Form<T> form) {
        return read(id, form).orElseThrow(() -> InvalidException.of("bigip.document.type", node + " has no " + id));
    }

    /**
     * Reads an integer.
     *
     * @param id name in the document
     * @return the value, or empty if it is not set and has no default
     */
    protected final OptionalLong readInteger(String id) {
        return read(id, Form.INTEGER).map(OptionalLong::of).orElse(OptionalLong.empty());
    }

    /**
     * Reads a number.
     *
     * @param id name in the document
     * @return the value, or empty if it is not set and has no default
     */
    protected final OptionalDouble readNumber(String id) {
        return read(id, Form.NUMBER).map(OptionalDouble::of).orElse(OptionalDouble.empty());
    }

    /**
     * Reads the values with a name that the document gives.
     *
     * @param <T> class of a value
     * @param form form of a value
     * @return each value by its name, in the order of the document
     */
    protected final <T> Map<String, T> readEntries(Form<T> form) {
        var entries = new java.util.LinkedHashMap<String, T>();
        if (node.facts.get("others") instanceof List<?> others) {
            for (var other : others) {
                var pair = (List<?>) other;
                entries.put((String) pair.get(0), form.take(this, (String) pair.get(0), pair.get(1)));
            }
        }
        return java.util.Collections.unmodifiableMap(entries);
    }

    /**
     * Reads the objects with a name that the document gives.
     *
     * @return each object by its name, in the order of the document
     */
    protected final Blocks<Block> readObjects() { return new Blocks<>(readEntries(Form.block(Block.class))); }

    /**
     * Reads the native object that the block sets.
     *
     * @param <T> class of the object
     * @param type class of the object
     * @return the object
     */
    protected final <T extends BigipObject> T readNative(Class<T> type) {
        return natives(1).stream().filter(type::isInstance).map(type::cast).findFirst()
            .orElseThrow(() -> InvalidException.of("bigip.document.type", node + " sets no " + type.getSimpleName()));
    }

    /** {@return each native object that the block sets, the main one first} */
    protected final List<BigipObject> readNatives() { return natives(Integer.MAX_VALUE); }

    /** {@return the native objects that the whole document sets} */
    protected final View readView() { return node.source.view(); }

    private List<BigipObject> natives(int most) {
        var place = node.facts.get("native") instanceof String text ? text : node.path();
        var view = node.source.view();
        var found = new ArrayList<BigipObject>();
        while (found.size() < most) {
            var key = DocumentObjects.at(view, place, found.size());
            if (key.isEmpty()) break;
            found.add(view.object(key.get()));
        }
        return List.copyOf(found);
    }
}

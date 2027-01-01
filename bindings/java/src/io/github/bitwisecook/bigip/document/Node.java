// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import io.github.bitwisecook.bigip.Json;
import java.util.List;
import java.util.Map;
import java.util.Optional;

/** The place of a block in its document. It is beside the block, which can have a property of any name. */
public final class Node {
    /**
     * A link that leads to a block.
     *
     * @param object the nearest block that has the link
     * @param path JSON pointer of the link, such as {@code /web/app/service/pool}
     */
    public record User(Block object, String path) {}

    final Source source;
    final Map<?, ?> facts;
    final Map<?, ?> values;

    Node(Source source, Map<?, ?> facts, Map<?, ?> values) {
        this.source = source;
        this.facts = facts;
        this.values = values;
    }

    /** {@return the JSON pointer of the block, such as {@code /web/app/pool}} */
    public String path() { return (String) facts.get("path"); }

    /** {@return the name that the document gives to the block, such as {@code pool}} */
    public String name() { return Source.step(path().substring(path().lastIndexOf('/') + 1)); }

    /** {@return the class of the engine, such as {@code Monitor:http}, or empty if the types do not have it} */
    public Optional<String> type() { return Optional.ofNullable((String) facts.get("class")); }

    /** {@return the block that has this one, or empty for the whole document} */
    public Optional<Block> parent() { return Optional.ofNullable((String) facts.get("parent")).map(source::block); }

    /** {@return each link of the document that leads to the block} */
    public List<User> usedBy() {
        if (!(facts.get("used_by") instanceof List<?> users)) return List.of();
        return users.stream().map(user -> (Map<?, ?>) user)
            .map(user -> new User(source.block((String) user.get("object")), (String) user.get("path"))).toList();
    }

    /**
     * Returns whether the document gives a property. If not, a read gives the default or nothing.
     *
     * @param property name of the property in the document
     * @return true if the document gives it
     */
    public boolean isGiven(String property) { return Source.texts(facts.get("given")).contains(property); }

    /** {@return the names in the document that the class does not have} */
    public List<String> unknownProperties() { return Source.texts(facts.get("unknown")); }

    /** {@return the JSON of the block, with its secrets} */
    public String json() { return Json.write(source.jsonAt(path())); }

    /** {@return the path, with {@code *} in the place of a name that is a secret} */
    @Override
    public String toString() {
        var shown = facts.get("shown") instanceof String text ? text : path();
        return shown.isEmpty() ? "the document" : shown;
    }
}

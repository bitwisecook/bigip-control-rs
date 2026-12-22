// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import java.util.Arrays;
import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.NativeText;

/**
 * Key of an object: its authority, its kind and its name.
 *
 * @param authority authority that owns the object
 * @param kind kind in catalogue form, such as {@code "ltm/pool"}
 * @param name name that the authority recorded, which is usually a full path
 */
public record ObjectIdentity(String authority, String kind, String name) {
    /**
     * Makes a key.
     *
     * @param authority authority that owns the object
     * @param kind kind in catalogue form, such as {@code "ltm/pool"}
     * @param name name that the authority recorded
     */
    public ObjectIdentity {
        Objects.requireNonNull(authority, "authority");
        Objects.requireNonNull(kind, "kind");
        Objects.requireNonNull(name, "name");
    }

    private static ObjectIdentity fromNative(byte[] authority, byte[] kind, byte[] name) {
        return new ObjectIdentity(NativeText.decode(authority), NativeText.decode(kind), NativeText.decode(name));
    }

    /**
     * Returns the partition: the first folder of the name.
     *
     * @return the partition, or empty if the name is not a full path
     */
    public Optional<String> partition() {
        return path().map(ObjectPath::partition);
    }

    /**
     * Returns the components of the name.
     *
     * @return the full path, or empty if the name is not a full path
     */
    public Optional<ObjectPath> path() {
        if (!name.startsWith("/")) return Optional.empty();
        var components = name.substring(1).split("/", -1);
        if (components.length < 2 ||
            Arrays.stream(components).anyMatch(part -> part.isEmpty() || part.equals(".") || part.equals(".."))) {
            return Optional.empty();
        }
        return Optional.of(new ObjectPath(components[0], Arrays.asList(components).subList(1, components.length - 1),
            components[components.length - 1]));
    }
}

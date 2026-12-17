// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import java.util.Arrays;
import java.util.Optional;
import io.github.bitwisecook.bigip.NativeText;

/**
 * Identity of an object in an estate.
 *
 * @param authority authority that owns the object
 * @param partition partition that the authority recorded
 * @param kind object kind
 * @param name name that the authority recorded, which is usually a full path
 */
public record ObjectIdentity(String authority, String partition, ObjectKind kind, String name) {
    private static ObjectIdentity fromNative(byte[] authority, byte[] partition, int kind, byte[] name) {
        return new ObjectIdentity(NativeText.decode(authority), NativeText.decode(partition),
            ObjectKind.fromNative(kind), NativeText.decode(name));
    }

    /**
     * Returns the components of the name.
     *
     * @return the full path, or empty if the name is not a full path in the
     *     recorded partition
     */
    public Optional<ObjectPath> path() {
        if (!name.startsWith("/")) return Optional.empty();
        var components = name.substring(1).split("/", -1);
        if (components.length < 2 || !components[0].equals(partition) ||
            Arrays.stream(components).anyMatch(part -> part.isEmpty() || part.equals(".") || part.equals(".."))) {
            return Optional.empty();
        }
        return Optional.of(new ObjectPath(partition, Arrays.asList(components).subList(1, components.length - 1),
            components[components.length - 1]));
    }
}

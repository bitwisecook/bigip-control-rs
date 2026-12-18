// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Objects;
import java.util.Optional;

/**
 * One change of a preview.
 *
 * @param kind catalogue kind of the object
 * @param name full name of the object
 * @param path path of the field
 * @param classification such as {@code managed_change}, {@code pending} or {@code no_change}
 * @param before value before the change, if there is one
 * @param operation the edit: {@code set}, {@code clear}, {@code pending}, {@code secret} and others
 * @param value value of the edit, if there is one. A secret has no value here
 */
public record Change(String kind, String name, List<String> path, String classification,
                     Optional<Value> before, String operation, Optional<Value> value) {
    /** Keeps an immutable copy of the path. */
    public Change {
        Objects.requireNonNull(kind, "kind");
        Objects.requireNonNull(name, "name");
        path = List.copyOf(path);
        Objects.requireNonNull(classification, "classification");
        Objects.requireNonNull(before, "before");
        Objects.requireNonNull(operation, "operation");
        Objects.requireNonNull(value, "value");
    }
}

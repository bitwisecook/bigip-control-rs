// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import java.util.List;

/**
 * Full path of an object.
 *
 * @param partition first component of the path
 * @param folders folders below the partition, in order
 * @param name last component of the path
 */
public record ObjectPath(String partition, List<String> folders, String name) {
    /** Keeps an immutable copy of the folders. */
    public ObjectPath { folders = List.copyOf(folders); }

    /** @return the full path, with slashes */
    @Override public String toString() {
        return "/" + partition + "/" + (folders.isEmpty() ? "" : String.join("/", folders) + "/") + name;
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import io.github.bitwisecook.bigip.adaptor.DocumentObjects;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.model.BigipObject;
import java.util.List;
import java.util.Objects;
import java.util.Optional;

/**
 * An object of a device that a document names with its path.
 *
 * @param path the full path, such as {@code /Common/http}, or the ID of an object that has no path
 * @param kinds the kinds that the object can have. {@code ltm/monitor/*} is each monitor. It is empty if
 *     the types do not say
 * @param address the address in the REST service, if the document names the object with one
 */
public record DeviceLink(String path, List<String> kinds, Optional<String> address) {
    /** Keeps an immutable copy of the kinds. */
    public DeviceLink {
        Objects.requireNonNull(path, "path");
        Objects.requireNonNull(address, "address");
        kinds = List.copyOf(kinds);
    }

    /**
     * Makes a link to an object that has a path.
     *
     * @param path the full path
     * @param kinds the kinds that the object can have
     */
    public DeviceLink(String path, String... kinds) { this(path, List.of(kinds), Optional.empty()); }

    /**
     * Returns the object in a view of the device.
     *
     * @param view view from a load of the device
     * @return the object
     * @throws io.github.bitwisecook.bigip.errors.NotLoadedException if the load did not read a kind that
     *     the object can have
     * @throws io.github.bitwisecook.bigip.errors.NotFoundException if the device does not have the object
     */
    public BigipObject find(View view) { return view.object(DocumentObjects.named(view, kinds, path)); }

    /** {@return the path} */
    @Override public String toString() { return path; }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.adaptor.ViewLinks;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.InvalidException;

/**
 * One link of a field that is set. It has the name of its target also when the view does not have
 * the target.
 *
 * @param <T> the class of the target
 */
public final class Link<T extends BigipObject> {
    private final View view;
    private final ViewLinks.Entry entry;
    private final Class<T> type;

    Link(View view, ViewLinks.Entry entry, Class<T> type) {
        this.view = view;
        this.entry = entry;
        this.type = type;
    }

    /** {@return the full name of the target} */
    public String name() { return entry.name(); }

    /** {@return true if the view has the target} */
    public boolean isLoaded() { return entry.target().isPresent(); }

    /** {@return why the link leads to no object, such as an object that the load did not read} */
    public Optional<BigipException> error() { return entry.error(); }

    /**
     * Follows the link. No I/O.
     *
     * @return the target
     * @throws io.github.bitwisecook.bigip.errors.NotLoadedException if the load did not read the target
     * @throws io.github.bitwisecook.bigip.errors.NotFoundException if the device does not have it
     */
    public T get() {
        if (entry.error().isPresent()) throw entry.error().get();
        var target = view.object(entry.target().orElseThrow());
        if (type.isInstance(target)) return type.cast(target);
        throw InvalidException.of("bigip.view.kind", target + " has another kind than the field permits");
    }

    /** {@return the name, and the reason of a link that leads to no object} */
    @Override
    public String toString() { return entry.reason().map(reason -> name() + " (" + reason + ")").orElseGet(this::name); }
}

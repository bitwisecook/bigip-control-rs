// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.util.AbstractList;
import java.util.List;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.adaptor.ViewLinks;

/**
 * The objects at the end of the links of a field, in the order of the device. It never changes. A
 * link that leads to no object throws its own exception from {@link #get}, and does not hide the
 * other objects: {@link #links} gives each link with its state.
 *
 * <pre>{@code
 * for (var profile : server.profiles().ofType(ProfileClientSsl.class)) { ... }
 * }</pre>
 *
 * @param <T> the class of the objects
 */
public final class Links<T extends BigipObject> extends AbstractList<T> {
    private final TypedObject from;
    private final String field;
    private final String through;
    private final List<Link<T>> links;

    Links(TypedObject from, String field, String through, Class<T> type) {
        this(from, field, through, type, null);
    }

    private Links(TypedObject from, String field, String through, Class<T> type, String kind) {
        this.from = from;
        this.field = field;
        this.through = through;
        View view = from.view();
        links = view.links().of(from.ref(), field, through, kind).stream().filter(ViewLinks.Entry::isSet)
            .map(entry -> new Link<>(view, entry, type)).toList();
    }

    /**
     * Follows one link.
     *
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the link leads to no object. The
     *     exceptions of {@link Link#get}
     */
    @Override
    public T get(int index) { return links.get(index).get(); }

    @Override
    public int size() { return links.size(); }

    /** {@return each link with its state} */
    public List<Link<T>> links() { return links; }

    /** {@return the full name of each target, also of one that the view does not have} */
    public List<String> names() { return links.stream().map(Link::name).toList(); }

    /**
     * Returns the objects of one class. It leaves out each object of another kind. It keeps a link
     * that leads to no object if the object could be of the kind.
     *
     * @param <K> the class
     * @param type class of the objects
     * @return the objects
     */
    public <K extends TypedObject> Links<K> ofType(Class<K> type) {
        return new Links<>(from, field, through, type, Kinds.of(type));
    }

    /** {@return the links, for people} */
    @Override
    public String toString() { return links.toString(); }
}

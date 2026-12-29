// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.util.List;

/**
 * The objects that use an object.
 *
 * @param users each user, in the order of their keys
 * @param complete true if the load read every kind that can use the object. If it is false, an empty
 *     list does not prove that nothing uses it
 */
public record Users(List<User> users, boolean complete) {
    /**
     * An object with a link to another one.
     *
     * @param object the object that has the link. The user of a certificate is an entry of a profile,
     *     and {@link #owner} gives that profile
     * @param field catalogue name of the field of the link
     */
    public record User(BigipObject object, String field) {
        /** {@return the object that has the user as a part, or the user itself} */
        public BigipObject owner() {
            var owner = object;
            while (owner.parent().isPresent()) owner = owner.parent().get();
            return owner;
        }
    }

    /** Keeps an immutable copy. */
    public Users { users = List.copyOf(users); }
}

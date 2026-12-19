// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Objects;
import java.util.OptionalLong;

/**
 * An ownership claim of one object, in the journal of the adaptor. It never changes.
 *
 * @param authority authority of the device
 * @param key key of the object
 * @param owner owner, such as an application
 * @param managed fields that the owner manages. Empty for the full object
 * @param revision revision of the object at the adoption, if the source gave one
 * @param digest digest of the object at the adoption
 * @param actor who adopted it
 * @param approval approval of the adoption, such as a change ticket
 * @param at seconds since 1970 of the adoption
 */
public record Claim(String authority, Key key, String owner, List<String> managed, OptionalLong revision,
                    String digest, String actor, String approval, long at) {
    /** Keeps an immutable copy, and makes sure that no field is null. */
    public Claim {
        Objects.requireNonNull(authority, "authority");
        Objects.requireNonNull(key, "key");
        Objects.requireNonNull(owner, "owner");
        managed = List.copyOf(managed);
        Objects.requireNonNull(revision, "revision");
        Objects.requireNonNull(digest, "digest");
        Objects.requireNonNull(actor, "actor");
        Objects.requireNonNull(approval, "approval");
    }
}

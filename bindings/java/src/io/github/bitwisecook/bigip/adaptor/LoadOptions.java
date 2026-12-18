// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Arrays;
import java.util.List;
import java.util.Objects;
import java.util.Optional;

/**
 * What a load reads: every object of a kind, or objects by key, or both, and the links to follow.
 *
 * <pre>{@code
 * device.load(LoadOptions.keys(pool).follow("monitor"))
 * }</pre>
 *
 * @param kind every object of this catalogue kind, or empty
 * @param keys objects by key
 * @param follow link paths to follow, such as {@code pool}
 * @param whole the account sees every partition, so a missing object is absent
 */
public record LoadOptions(Optional<String> kind, List<Key> keys, List<String> follow, boolean whole) {
    /** Keeps immutable copies. */
    public LoadOptions {
        Objects.requireNonNull(kind, "kind");
        keys = List.copyOf(keys);
        follow = List.copyOf(follow);
    }

    /**
     * Reads every object of a kind.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @return the options
     */
    public static LoadOptions kind(String kind) {
        return new LoadOptions(Optional.of(kind), List.of(), List.of(), false);
    }

    /**
     * Reads objects by key.
     *
     * @param keys keys
     * @return the options
     */
    public static LoadOptions keys(Key... keys) {
        return new LoadOptions(Optional.empty(), Arrays.asList(keys), List.of(), false);
    }

    /**
     * Reads objects by key.
     *
     * @param keys keys
     * @return the options
     */
    public static LoadOptions keys(List<Key> keys) {
        return new LoadOptions(Optional.empty(), keys, List.of(), false);
    }

    /**
     * Also follows these link paths.
     *
     * @param paths link paths, such as {@code pool}
     * @return new options
     */
    public LoadOptions follow(String... paths) { return new LoadOptions(kind, keys, Arrays.asList(paths), whole); }

    /**
     * Says whether the account sees every partition.
     *
     * @param whole true if a missing object is absent
     * @return new options
     */
    public LoadOptions whole(boolean whole) { return new LoadOptions(kind, keys, follow, whole); }
}

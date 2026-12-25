// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.time.Duration;
import java.util.Arrays;
import java.util.List;
import java.util.Optional;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.model.Kinds;
import io.github.bitwisecook.bigip.model.TypedObject;

/**
 * What a load reads: every object of some kinds, or objects by key, or both, and the links to follow.
 *
 * <pre>{@code
 * device.load(LoadOptions.of(Virtual.class).follow("default-pool"))
 * }</pre>
 *
 * @param kinds every object of each of these catalogue kinds
 * @param keys objects by key
 * @param follow link paths to follow, such as {@code default-pool}
 * @param whole the account sees every partition, so a missing object is absent
 * @param partial keep the load if the device refuses a kind. {@link View#refused} gives its error
 * @param maxAge greatest age of an answer from a cache. Empty is the limit of the cache, and zero makes
 *     the device answer
 */
public record LoadOptions(List<String> kinds, List<Key> keys, List<String> follow, boolean whole, boolean partial,
                          Optional<Duration> maxAge) {
    /** Keeps immutable copies. */
    public LoadOptions {
        kinds = List.copyOf(kinds);
        keys = List.copyOf(keys);
        follow = List.copyOf(follow);
        maxAge.ifPresent(NativeText::milliseconds);
    }

    /**
     * Makes options with the limit of the cache as the greatest age.
     *
     * @param kinds every object of each of these catalogue kinds
     * @param keys objects by key
     * @param follow link paths to follow
     * @param whole the account sees every partition
     * @param partial keep the load if the device refuses a kind
     */
    public LoadOptions(List<String> kinds, List<Key> keys, List<String> follow, boolean whole, boolean partial) {
        this(kinds, keys, follow, whole, partial, Optional.empty());
    }

    /**
     * Reads every object of some classes.
     *
     * @param types classes, such as {@code Virtual.class}
     * @return the options
     */
    @SafeVarargs
    public static LoadOptions of(Class<? extends TypedObject>... types) {
        return kinds(Arrays.stream(types).map(Kinds::of).toArray(String[]::new));
    }

    /**
     * Reads every object of some kinds.
     *
     * @param kinds catalogue kinds, such as {@code ltm/pool}
     * @return the options
     */
    public static LoadOptions kinds(String... kinds) {
        return new LoadOptions(Arrays.asList(kinds), List.of(), List.of(), false, false);
    }

    /**
     * Reads objects by key.
     *
     * @param keys keys
     * @return the options
     */
    public static LoadOptions keys(Key... keys) { return keys(Arrays.asList(keys)); }

    /**
     * Reads objects by key.
     *
     * @param keys keys
     * @return the options
     */
    public static LoadOptions keys(List<Key> keys) {
        return new LoadOptions(List.of(), keys, List.of(), false, false);
    }

    /**
     * Also follows these link paths.
     *
     * @param paths catalogue names of the fields, with a point between two of them, such as
     *     {@code profiles.cert-key-chain.cert}
     * @return new options
     */
    public LoadOptions follow(String... paths) {
        return new LoadOptions(kinds, keys, Arrays.asList(paths), whole, partial, maxAge);
    }

    /**
     * Says whether the account sees every partition.
     *
     * @param whole true if a missing object is absent
     * @return new options
     */
    public LoadOptions whole(boolean whole) { return new LoadOptions(kinds, keys, follow, whole, partial, maxAge); }

    /**
     * Says whether to keep the load if the device refuses a kind.
     *
     * @param partial true to keep it
     * @return new options
     */
    public LoadOptions partial(boolean partial) { return new LoadOptions(kinds, keys, follow, whole, partial, maxAge); }

    /**
     * Limits the age of an answer from a cache.
     *
     * @param maxAge greatest age. {@link Duration#ZERO} makes the device answer
     * @return new options
     * @throws IllegalArgumentException if the age is negative
     */
    public LoadOptions maxAge(Duration maxAge) {
        return new LoadOptions(kinds, keys, follow, whole, partial, Optional.of(maxAge));
    }
}

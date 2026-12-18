// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Objects;
import java.util.Optional;

/**
 * One field that two drivers of a device give with different values. The view keeps the value of
 * the first driver in the order of the profile.
 *
 * @param key the object or the part
 * @param field catalogue name of the field
 * @param kept the value that the view keeps, or empty
 * @param source the driver of the kept value
 * @param others the driver and the value of each other driver, in the order of the profile
 */
public record SourceDifference(Key key, String field, Optional<Field> kept, String source, List<Other> others) {
    /** Keeps an immutable copy. */
    public SourceDifference {
        Objects.requireNonNull(key, "key");
        Objects.requireNonNull(field, "field");
        Objects.requireNonNull(kept, "kept");
        Objects.requireNonNull(source, "source");
        others = List.copyOf(others);
    }

    /**
     * The value of a field from another driver.
     *
     * @param source the other driver, such as {@code rest}
     * @param field the field as that driver gives it
     */
    public record Other(String source, Field field) {
        /** Makes sure that no part is null. */
        public Other {
            Objects.requireNonNull(source, "source");
            Objects.requireNonNull(field, "field");
        }
    }
}

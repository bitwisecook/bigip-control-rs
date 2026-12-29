// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.time.Instant;
import java.util.Arrays;
import java.util.List;
import java.util.Map;

/**
 * Observations copied from one running member, for discovery.
 *
 * @param authority configuration authority label
 * @param member verified physical member
 * @param version BIG-IP software version
 * @param build BIG-IP software build
 * @param readAt capture time
 * @param observations independent immutable copies of the rows, in read order
 */
public record RestInventory(String authority, String member, String version, String build,
                            Instant readAt, List<Observation> observations) {
    /** Keeps an immutable copy of the observations. */
    public RestInventory {
        observations = List.copyOf(observations);
    }

    private static RestInventory decode(Object[] parts) {
        var observations = Arrays.stream((Object[]) parts[5])
            .map(row -> FromNative.observation(row, Map.of())).toList();
        return new RestInventory(
            FromNative.text(parts[0]), FromNative.text(parts[1]), FromNative.text(parts[2]),
            FromNative.text(parts[3]), Instant.ofEpochMilli(FromNative.number(parts[4])), observations);
    }
}

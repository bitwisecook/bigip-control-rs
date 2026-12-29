// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.time.Instant;
import java.util.Arrays;
import java.util.List;
import java.util.OptionalDouble;
import java.util.OptionalLong;
import io.github.bitwisecook.bigip.NativeText;

/**
 * Owned RRD history from one verified physical member and software build.
 *
 * @param member physical member
 * @param version BIG-IP software version
 * @param build BIG-IP software build
 * @param query requested history window
 * @param readStartedAt start of member verification
 * @param columns native column names in row value order
 * @param observedStepSeconds cadence established by the returned rows, if known
 * @param rows immutable rows in timestamp order
 */
public record RrdSample(String member, String version, String build, RrdQuery query,
                        Instant readStartedAt, List<String> columns, OptionalLong observedStepSeconds,
                        List<Row> rows) {
    /** Keeps immutable copies of the columns and rows. */
    public RrdSample {
        columns = List.copyOf(columns);
        rows = List.copyOf(rows);
    }

    /**
     * One consolidated interval. An empty value is unknown.
     *
     * @param time end of the consolidated interval
     * @param first reading in the first column
     * @param second reading in the second column
     */
    public record Row(Instant time, OptionalDouble first, OptionalDouble second) {
        private Row(long seconds, boolean hasFirst, double first, boolean hasSecond, double second) {
            this(Instant.ofEpochSecond(seconds), hasFirst ? OptionalDouble.of(first) : OptionalDouble.empty(),
                hasSecond ? OptionalDouble.of(second) : OptionalDouble.empty());
        }
    }

    static RrdSample decode(Object[] parts, RrdQuery query) {
        return new RrdSample(
            NativeText.decode((byte[]) parts[0]), NativeText.decode((byte[]) parts[1]),
            NativeText.decode((byte[]) parts[2]), query, Instant.ofEpochMilli((long) parts[3]),
            List.of(NativeText.decode((byte[]) parts[4]), NativeText.decode((byte[]) parts[5])),
            parts[6] != null ? OptionalLong.of((long) parts[6]) : OptionalLong.empty(),
            Arrays.asList((Row[]) parts[7]));
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.time.Instant;
import java.util.Objects;

/**
 * An AVERAGE history window.
 *
 * @param dataset fixed device-wide dataset
 * @param start exclusive lower timestamp, at whole-second precision
 * @param end inclusive upper timestamp, at whole-second precision
 * @param resolutionSeconds requested archive resolution, in seconds
 */
public record RrdQuery(RrdDataset dataset, Instant start, Instant end, long resolutionSeconds) {
    /** Checks the window and resolution before any device access. */
    public RrdQuery {
        Objects.requireNonNull(dataset, "dataset");
        Objects.requireNonNull(start, "start");
        Objects.requireNonNull(end, "end");
        if (start.getEpochSecond() <= 0 || !end.isAfter(start) || start.getNano() != 0 || end.getNano() != 0)
            throw new IllegalArgumentException("RRD history requires an increasing absolute window at whole-second precision");
        if (resolutionSeconds <= 0 || resolutionSeconds > 0xffff_ffffL)
            throw new IllegalArgumentException("RRD history requires a positive unsigned 32-bit resolution");
    }
}

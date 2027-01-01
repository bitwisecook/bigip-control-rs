// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.driver

import io.github.bitwisecook.bigip.driver.RrdDataset as JavaRrdDataset
import io.github.bitwisecook.bigip.driver.RrdQuery as JavaRrdQuery
import io.github.bitwisecook.bigip.driver.RrdSample as JavaRrdSample
import java.time.Instant

/** A fixed device-wide round-robin database (RRD). */
typealias RrdDataset = JavaRrdDataset

/** An AVERAGE history window. [start] is exclusive and [end] is inclusive, at whole-second precision. */
data class RrdQuery(
    val dataset: RrdDataset,
    val start: Instant,
    val end: Instant,
    val resolutionSeconds: Long,
) {
    internal fun java() = JavaRrdQuery(dataset, start, end, resolutionSeconds)
}

/** The end of one consolidated interval and its two readings. Null marks an unknown value. */
data class RrdRow(val time: Instant, val first: Double?, val second: Double?)

/** Owned RRD history from one verified member and software build. */
data class RrdSample(
    val member: String,
    val version: String,
    val build: String,
    val query: RrdQuery,
    val readStartedAt: Instant,
    val columns: List<String>,
    val observedStepSeconds: Long?,
    val rows: List<RrdRow>,
) {
    internal constructor(sample: JavaRrdSample, query: RrdQuery) : this(
        sample.member(), sample.version(), sample.build(), query, sample.readStartedAt(),
        sample.columns(), sample.observedStepSeconds().let { if (it.isPresent) it.asLong else null },
        sample.rows().map { row ->
            RrdRow(row.time(), row.first().let { if (it.isPresent) it.asDouble else null },
                row.second().let { if (it.isPresent) it.asDouble else null })
        },
    )
}

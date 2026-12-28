// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.application

import io.github.bitwisecook.bigip.application.Application as JavaApplication

/** The ordered stages, traffic allocations and object dependencies of a release. */
typealias ReleasePlan = JavaApplication.ReleasePlan

/**
 * Plans a release from its blue and green revisions. Use [plan] before you read an estate.
 *
 * <a href="../../../../bindings/kotlin/docs/application-and-estate.html#plan-a-release">Run the release plan fixture</a>.
 */
object Application {
    /**
     * Plans a release from a UTF-8 JSON [document]. This call is synchronous and does no I/O.
     * Each stage gives its traffic allocation and the steps in dependency order.
     * An invalid release throws [IllegalArgumentException].
     */
    fun plan(document: ByteArray): ReleasePlan = JavaApplication.plan(document)
}

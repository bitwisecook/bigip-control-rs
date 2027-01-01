// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.Observation
import io.github.bitwisecook.bigip.adaptor.ObjectClassification as JavaClassification

/** A class established by the observed marker. */
sealed interface ObjectClassification {
    /** The observation did not establish a class. */
    data object Unknown : ObjectClassification

    /** The observed marker identifies a system object. */
    data class System(val marker: Marker) : ObjectClassification

    /** The observed marker identifies an object outside the system set. */
    data class User(val marker: Marker) : ObjectClassification

    /** The marker's catalogue field, source and exact unsigned revision when available. */
    data class Marker(val field: String, val source: String, val revision: ULong?)
}

/** Classification evidence retained on the observation, even if a projection omits the marker. */
val Observation.objectClassification: ObjectClassification
    get() = when (val value = classification()) {
        JavaClassification.Unknown.INSTANCE -> ObjectClassification.Unknown
        is JavaClassification.Known -> {
            val revision = value.revision()
            val marker = ObjectClassification.Marker(
                value.field(), value.source(), if (revision.isPresent) revision.asLong.toULong() else null,
            )
            when (checkNotNull(value.kind())) {
                JavaClassification.Kind.SYSTEM -> ObjectClassification.System(marker)
                JavaClassification.Kind.USER -> ObjectClassification.User(marker)
            }
        }
        else -> error("Unrecognised native object classification")
    }

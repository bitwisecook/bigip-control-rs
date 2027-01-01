// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.WorkloadAssociations as JavaAssociations
import java.util.Optional

/** Read-only identities and attributed evidence for an estate workload lookup. */
object WorkloadAssociations {
    /** A selector for either direction of lookup. */
    sealed interface Lookup

    /** A workload within a provider's namespace. */
    data class WorkloadId(val provider: String, val name: String) : Lookup

    /** An authority-qualified object. [key] includes the parent for a part. */
    data class ObjectId(val authority: String, val key: Key) : Lookup

    /** One relationship. [ambiguity] is null for a definite match. */
    data class Match(val workload: WorkloadId, val objectId: ObjectId, val ambiguity: String? = null)

    /** One source's observation. Only a partial source with no rows may omit its revision. */
    data class Source(
        val source: String,
        val associations: List<Match>,
        val revision: String? = null,
        val partialReason: String? = null,
    )

    /** The validated selector and source coverage. The evidence grants no write authority. */
    data class Report(val lookup: Lookup, val sources: List<Source>)

    internal fun encode(lookup: Lookup): JavaAssociations.Lookup = when (lookup) {
        is WorkloadId -> JavaAssociations.WorkloadId(lookup.provider, lookup.name)
        is ObjectId -> JavaAssociations.ObjectId(lookup.authority, lookup.key)
    }

    internal fun decode(lookup: JavaAssociations.Lookup): Lookup = when (lookup) {
        is JavaAssociations.WorkloadId -> WorkloadId(lookup.provider(), lookup.name())
        is JavaAssociations.ObjectId -> ObjectId(lookup.authority(), lookup.key())
    }

    internal fun encode(source: Source): JavaAssociations.Source = JavaAssociations.Source(
        source.source, Optional.ofNullable(source.revision),
        source.associations.map { match ->
            JavaAssociations.Match(
                JavaAssociations.WorkloadId(match.workload.provider, match.workload.name),
                JavaAssociations.ObjectId(match.objectId.authority, match.objectId.key),
                Optional.ofNullable(match.ambiguity),
            )
        },
        Optional.ofNullable(source.partialReason),
    )

    internal fun decode(report: JavaAssociations.Report): Report = Report(
        decode(report.lookup()),
        report.sources().map { source ->
            Source(
                source.source(),
                source.associations().map { match ->
                    Match(
                        WorkloadId(match.workload().provider(), match.workload().name()),
                        ObjectId(match.`object`().authority(), match.`object`().key()),
                        match.ambiguity().orElse(null),
                    )
                },
                source.revision().orElse(null),
                source.partialReason().orElse(null),
            )
        },
    )
}

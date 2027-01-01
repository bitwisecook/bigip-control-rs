// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.CertificateExpiryInventory as JavaInventory
import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.View

/**
 * Configured certificate file evidence. [complete] covers the kind across all partitions without
 * a refusal, independently of whether a file has readable expiry.
 */
data class CertificateExpiryInventory(
    val authority: String,
    val readAt: JavaInventory.Timestamp?,
    val complete: Boolean,
    val refusal: JavaInventory.Refusal?,
    val files: List<CertificateFileExpiry>,
)

/** File-level expiry for a configured certificate file or bundle. */
data class CertificateFileExpiry(val key: Key, val expiry: CertificateExpiry)

/** Exact Unix time or the source reason that expiry is unavailable. */
sealed interface CertificateExpiry {
    /** An exact signed Unix timestamp. */
    data class Expires(val at: JavaInventory.Timestamp) : CertificateExpiry

    /** Availability, optional source reason and diagnostic. */
    data class Unavailable(
        val state: JavaInventory.State,
        val unreadReason: JavaInventory.UnreadReason?,
        val detail: String?,
    ) : CertificateExpiry
}

/**
 * Projects certificate file expiry from a loaded view without I/O. Load the certificate file kind
 * to obtain inventory coverage. The returned evidence remains usable after the adaptor closes.
 */
val View.certificateExpiry: CertificateExpiryInventory
    get() {
        val report = certificateExpiryInventory()
        return CertificateExpiryInventory(
            report.authority(), report.readAt().orElse(null), report.complete(), report.refusal().orElse(null),
            report.files().map { file ->
                val expiry = when (val value = checkNotNull(file.expiry())) {
                    is JavaInventory.Expires -> CertificateExpiry.Expires(value.at())
                    is JavaInventory.Unavailable -> CertificateExpiry.Unavailable(
                        value.state(), value.unreadReason().orElse(null), value.detail().orElse(null),
                    )
                }
                CertificateFileExpiry(file.key(), expiry)
            },
        )
    }

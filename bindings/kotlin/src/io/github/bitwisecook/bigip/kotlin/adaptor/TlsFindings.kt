// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.CertificateExpiryInventory.Timestamp
import io.github.bitwisecook.bigip.adaptor.SslProfileFinding as JavaProfile
import io.github.bitwisecook.bigip.adaptor.View

/** Public key metadata for a readable certificate. */
data class CertificatePublicKey(val algorithm: String, val bits: UInt, val curve: String?)

/** A certificate at a one-based position in a configured file. */
data class CertificateFinding(
    val path: String,
    val position: Long,
    val subject: String,
    val issuer: String,
    val expires: Timestamp,
    val key: CertificatePublicKey,
)

/** A present certificate file without per-certificate facts. */
data class UnreadCertificate(val path: String, val reason: String)

/** Owned certificate details and named files without per-certificate facts. */
data class CertificateFindings(
    val certificates: List<CertificateFinding>,
    val unread: List<UnreadCertificate>,
)

/** The BIG-IP side of a configured SSL profile. */
enum class SslSide { CLIENTSIDE, SERVERSIDE }

/** An effective cipher string or configured cipher group. */
sealed interface CipherSelection {
    data class Suites(val value: String) : CipherSelection
    data class Group(val path: String) : CipherSelection
}

/** Effective SSL profile settings. A null [postQuantumGroups] means unresolved. */
data class SslProfileFinding(
    val path: String,
    val side: SslSide,
    val ciphers: CipherSelection?,
    val postQuantumGroups: List<String>?,
)

/**
 * Projects readable certificates and unread files from the native view without I/O.
 * Coverage belongs to the source view. tmsh can give only the first entry of a bundle.
 */
val View.certificateFindings: CertificateFindings
    get() {
        val report = certificateFindings()
        return CertificateFindings(
            report.certificates().map { row ->
                val key = row.key()
                CertificateFinding(
                    row.path(), row.position(), row.subject(), row.issuer(), row.expires(),
                    CertificatePublicKey(key.algorithm(), key.bits().toUInt(), key.curve().orElse(null)),
                )
            },
            report.unread().map { UnreadCertificate(it.path(), it.reason()) },
        )
    }

/**
 * Resolves SSL profile settings from the native view without I/O.
 * Include the profile kinds, their parents and any custom cipher group rules.
 */
val View.sslProfileFindings: List<SslProfileFinding>
    get() = sslProfileFindings().map { row ->
        val side = when (checkNotNull(row.side())) {
            JavaProfile.Side.CLIENTSIDE -> SslSide.CLIENTSIDE
            JavaProfile.Side.SERVERSIDE -> SslSide.SERVERSIDE
        }
        val ciphers = when (val value = row.ciphers().orElse(null)) {
            is JavaProfile.CipherSuites -> CipherSelection.Suites(value.value())
            is JavaProfile.CipherGroup -> CipherSelection.Group(value.path())
            null -> null
        }
        SslProfileFinding(row.path(), side, ciphers, row.postQuantumGroups().orElse(null)?.toList())
    }

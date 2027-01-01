// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.CertificateExpiryInventory.Timestamp;

/**
 * Owned certificate details and named files without per-certificate facts.
 * Use the source view for coverage. A file can contain more than one certificate.
 *
 * @param certificates readable certificates in file and position order
 * @param unread present certificate files without readable facts
 */
public record CertificateFindings(List<Certificate> certificates, List<Unread> unread) {
    /** Copies both result lists. */
    public CertificateFindings {
        certificates = List.copyOf(certificates);
        unread = List.copyOf(unread);
    }

    /**
     * The public key of a certificate.
     *
     * @param algorithm lowercase standard name or the source's algorithm word
     * @param bits key size in bits
     * @param curve the named curve, if reported
     */
    public record PublicKey(String algorithm, long bits, Optional<String> curve) {}

    /**
     * A certificate at a one-based position in a configured file.
     *
     * @param path qualified file path
     * @param position one-based file position
     * @param subject subject in source display order
     * @param issuer issuer in source display order
     * @param expires exact signed Unix time
     * @param key reported public key metadata
     */
    public record Certificate(String path, long position, String subject, String issuer,
                              Timestamp expires, PublicKey key) {}

    /**
     * A present file without per-certificate details.
     *
     * @param path file path
     * @param reason source diagnostic
     */
    public record Unread(String path, String reason) {}

    static CertificateFindings decode(Object[] tree) {
        var certificates = new ArrayList<Certificate>();
        for (var item : (Object[]) tree[0]) {
            var row = (Object[]) item;
            var expires = CertificateExpiryInventory.timestamp(row[4]);
            var key = new PublicKey(FromNative.text(row[5]), FromNative.number(row[6]),
                Optional.ofNullable(FromNative.text(row[7])));
            certificates.add(new Certificate(FromNative.text(row[0]), FromNative.number(row[1]),
                FromNative.text(row[2]), FromNative.text(row[3]), expires, key));
        }
        var unread = new ArrayList<Unread>();
        for (var item : (Object[]) tree[1]) {
            var row = (Object[]) item;
            unread.add(new Unread(FromNative.text(row[0]), FromNative.text(row[1])));
        }
        return new CertificateFindings(certificates, unread);
    }
}

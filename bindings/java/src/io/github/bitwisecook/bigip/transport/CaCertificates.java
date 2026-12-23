// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.nio.file.Path;
import java.util.Objects;

/**
 * Your own certificate authorities, such as that of your company: PEM with one or more certificates.
 * {@link Connection#https(String, String, CaCertificates)} reads them.
 *
 * <p>The device must have a certificate with the name or the address that you connect to in its
 * subject alternative name. The certificate that a new BIG-IP makes for itself normally does not have
 * it, so it fails also as its own authority.
 */
public final class CaCertificates {
    final String file;
    final String pem;

    private CaCertificates(String file, String pem) {
        this.file = file;
        this.pem = pem;
    }

    /**
     * The authorities in a PEM file.
     *
     * @param file path of the file
     * @return the authorities
     */
    public static CaCertificates ofFile(Path file) {
        return new CaCertificates(Objects.requireNonNull(file, "file").toString(), null);
    }

    /**
     * The authorities in PEM text.
     *
     * @param pem the text
     * @return the authorities
     */
    public static CaCertificates ofPem(String pem) {
        return new CaCertificates(null, Objects.requireNonNull(pem, "pem"));
    }
}

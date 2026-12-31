// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;

/**
 * The reviewed encrypted archive and the exact physical REST member expected to supply it.
 * @param member physical member identity, such as {@code machineId:edge}
 * @param software expected version and build
 * @param name UCS basename
 * @param size exact reviewed length in bytes
 * @param sha256 reviewed SHA-256 digest in hexadecimal
 */
public record EncryptedUcsRequest(String member, DeviceIdentity software, String name, long size, String sha256) {
    /** Creates the reviewed request. */
    public EncryptedUcsRequest {
        Objects.requireNonNull(member, "member");
        Objects.requireNonNull(software, "software");
        Objects.requireNonNull(name, "name");
        Objects.requireNonNull(sha256, "sha256");
        if (size < 0) throw new IllegalArgumentException("The UCS size cannot be negative");
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

/**
 * Evidence of a complete encrypted UCS transfer from the expected physical member.
 * @param member verified physical member identity
 * @param software verified version and build
 * @param size bytes staged and verified
 * @param sha256 verified SHA-256 digest in hexadecimal
 */
public record EncryptedUcsReceipt(String member, DeviceIdentity software, long size, String sha256) {}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

/**
 * The software of a device.
 *
 * @param version version, such as {@code 21.1.0}
 * @param build build
 */
public record DeviceIdentity(String version, String build) {}

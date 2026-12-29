// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Map;

/**
 * What the account of the first connection of a device can see.
 *
 * @param account name of the account
 * @param shell {@code bash}, {@code tmsh} or {@code none}
 * @param roles role in each partition. The partition {@code all-partitions} is every partition
 * @param seesAllPartitions true if the account sees the objects of every partition
 */
public record AccountAccess(String account, String shell, Map<String, String> roles, boolean seesAllPartitions) {
    /** Keeps an immutable copy. */
    public AccountAccess { roles = Map.copyOf(roles); }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

/**
 * What a cache of a device holds now.
 *
 * @param entries answers that it keeps
 * @param bytes their approximate size
 * @param hits answers that it gave
 * @param misses questions that it asked the device
 * @param writes writes that run or are in doubt. If there is one, each read goes to the device
 */
public record CacheStatus(long entries, long bytes, long hits, long misses, long writes) {}

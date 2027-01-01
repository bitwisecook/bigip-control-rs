// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

/**
 * The copy that traffic uses in the place of an original.
 *
 * @param key the copy
 * @param version digest of its state, which changes with each change of the copy
 */
public record PresentCopy(Key key, String version) {}

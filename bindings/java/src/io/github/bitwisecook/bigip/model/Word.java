// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


/** A word of a field that takes only some words, such as {@code reset}. */
public interface Word {
    /** {@return the word as the device writes it, or an empty text for {@code UNRECOGNISED}} */
    String text();
}

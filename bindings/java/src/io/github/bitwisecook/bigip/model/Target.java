// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import io.github.bitwisecook.bigip.adaptor.Key;

/** Something that a link can lead to: an object, or only the name of one. */
public interface Target {
    /** {@return the key: the kind and the full name} */
    Key ref();
}

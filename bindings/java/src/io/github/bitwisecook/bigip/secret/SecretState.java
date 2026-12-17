// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

/** How the device shows a field after the write. */
public enum SecretState {
    /** The device shows text that it encrypted with its master key. */ ENCRYPTED,
    /**
     * The device accepted the change, but it does not show the field. REST also ignores a field
     * that the object does not have, so examine the name of the field.
     */
    NOT_SHOWN
}

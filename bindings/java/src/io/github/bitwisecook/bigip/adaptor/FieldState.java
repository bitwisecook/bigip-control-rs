// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

/** The state of a field of an observation. */
public enum FieldState {
    /** The field has a value. */
    KNOWN,
    /** The source gave an explicit null. */
    NULL,
    /** The source proved that the field is not set. */
    UNSET,
    /** The source did not give the field. */
    UNREAD,
    /** A value that the catalogue does not describe, as the source wrote it. */
    OPAQUE
}

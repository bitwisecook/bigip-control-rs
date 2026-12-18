// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

/** Whether an object exists. */
public enum Presence {
    /** The object exists. */
    PRESENT,
    /** A read proved that the object does not exist. */
    ABSENT,
    /** No source can tell. */
    UNKNOWN
}

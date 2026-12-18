// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The object exists, a lock is held, or a fence exists. Read again and plan again. */
public sealed class ConflictException extends BigipException permits LostRaceException {
    private static final long serialVersionUID = 1L;

    ConflictException(Details details) { super(details); }
}

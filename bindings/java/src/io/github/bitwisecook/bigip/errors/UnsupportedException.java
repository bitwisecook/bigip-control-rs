// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The build, the driver or the carrier cannot do this. Use another profile, or do not do it. */
public final class UnsupportedException extends BigipException {
    private static final long serialVersionUID = 1L;

    UnsupportedException(Details details) { super(details); }
}

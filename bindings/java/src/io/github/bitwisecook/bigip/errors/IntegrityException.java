// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** A digest, a readback, an audit or an invariant does not agree. Stop, and report. */
public final class IntegrityException extends BigipException {
    private static final long serialVersionUID = 1L;

    IntegrityException(Details details) { super(details); }
}

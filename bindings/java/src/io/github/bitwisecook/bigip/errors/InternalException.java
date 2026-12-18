// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** A fault in the library. Report it. */
public final class InternalException extends BigipException {
    private static final long serialVersionUID = 1L;

    InternalException(Details details) { super(details); }
}

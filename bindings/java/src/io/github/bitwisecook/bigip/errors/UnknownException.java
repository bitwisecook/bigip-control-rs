// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** A class that this version does not know. It is never retryable here; handle it by its code. */
public final class UnknownException extends BigipException {
    private static final long serialVersionUID = 1L;

    UnknownException(Details details) { super(details); }
}

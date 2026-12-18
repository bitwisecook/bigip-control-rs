// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/**
 * Some items or participants failed and others succeeded. {@link #record()} has the outcome of each
 * item as JSON. It is never retryable.
 */
public final class PartialException extends BigipException {
    private static final long serialVersionUID = 1L;

    PartialException(Details details) { super(details); }
}

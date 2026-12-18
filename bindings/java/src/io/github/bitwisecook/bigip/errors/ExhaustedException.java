// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** A limit of the device or of the caller, after the retries. Try later, or less. */
public final class ExhaustedException extends BigipException {
    private static final long serialVersionUID = 1L;

    ExhaustedException(Details details) { super(details); }
}

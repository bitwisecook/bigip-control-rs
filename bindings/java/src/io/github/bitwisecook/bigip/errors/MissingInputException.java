// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** A secret, a file or a value is not available. Supply it. */
public final class MissingInputException extends BigipException {
    private static final long serialVersionUID = 1L;

    MissingInputException(Details details) { super(details); }
}

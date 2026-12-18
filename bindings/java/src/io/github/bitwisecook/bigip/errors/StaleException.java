// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The baseline changed after the plan. Read again and plan again. */
public final class StaleException extends BigipException {
    private static final long serialVersionUID = 1L;

    StaleException(Details details) { super(details); }
}

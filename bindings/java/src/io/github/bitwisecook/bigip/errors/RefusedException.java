// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The device examined the change and refused it. Fix the change. */
public final class RefusedException extends BigipException {
    private static final long serialVersionUID = 1L;

    RefusedException(Details details) { super(details); }
}

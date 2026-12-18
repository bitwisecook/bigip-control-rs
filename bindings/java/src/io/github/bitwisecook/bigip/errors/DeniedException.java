// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The role or the partition does not permit the operation. Use another account. */
public final class DeniedException extends BigipException {
    private static final long serialVersionUID = 1L;

    DeniedException(Details details) { super(details); }
}

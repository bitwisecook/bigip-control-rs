// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The object, the file or the task does not exist. Create it, or read again. */
public final class NotFoundException extends BigipException {
    private static final long serialVersionUID = 1L;

    NotFoundException(Details details) { super(details); }
}

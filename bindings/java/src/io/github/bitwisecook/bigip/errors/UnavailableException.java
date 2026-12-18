// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The device or a service did not answer, after the retries. Try later. */
public final class UnavailableException extends BigipException {
    private static final long serialVersionUID = 1L;

    UnavailableException(Details details) { super(details); }
}

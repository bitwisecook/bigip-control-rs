// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** A phase deadline of the run passed before an effect was possibly delivered. The end of a wait is never this type. */
public final class DeadlineException extends BigipException {
    private static final long serialVersionUID = 1L;

    DeadlineException(Details details) { super(details); }
}

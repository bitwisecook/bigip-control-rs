// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** A property reached a link or a kind that the view did not load. No I/O took place. Load it, then read again. */
public final class NotLoadedException extends InvalidException {
    private static final long serialVersionUID = 1L;

    NotLoadedException(Details details) { super(details); }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The request is not correct: a field, a value, a path or a plan. Fix the input. */
public sealed class InvalidException extends BigipException permits NotLoadedException {
    private static final long serialVersionUID = 1L;

    InvalidException(Details details) { super(details); }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The device refused the credentials, also after one new login. Fix the credentials. */
public final class UnauthenticatedException extends BigipException {
    private static final long serialVersionUID = 1L;

    UnauthenticatedException(Details details) { super(details); }
}

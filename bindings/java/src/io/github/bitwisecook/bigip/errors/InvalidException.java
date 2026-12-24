// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The request is not correct: a field, a value, a path or a plan. Fix the input. */
public sealed class InvalidException extends BigipException permits NotLoadedException {
    private static final long serialVersionUID = 1L;

    InvalidException(Details details) { super(details); }

    /**
     * Makes the exception for a value that a view cannot give. Only the packages of this binding use it.
     *
     * @param code stable code
     * @param message line for a person
     * @return the exception
     */
    public static InvalidException of(String code, String message) {
        return (InvalidException) describe(local("invalid", code, message, null));
    }
}

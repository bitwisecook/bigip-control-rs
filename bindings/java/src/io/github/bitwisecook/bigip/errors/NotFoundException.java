// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

/** The object, the file or the task does not exist. Create it, or read again. */
public final class NotFoundException extends BigipException {
    private static final long serialVersionUID = 1L;

    NotFoundException(Details details) { super(details); }

    /**
     * Makes the exception for an object that a view does not have. Only the packages of this binding
     * use it.
     *
     * @param code stable code
     * @param message line for a person
     * @param target the object
     * @return the exception
     */
    public static NotFoundException of(String code, String message, String target) {
        return new NotFoundException(local("not-found", code, message, target));
    }
}

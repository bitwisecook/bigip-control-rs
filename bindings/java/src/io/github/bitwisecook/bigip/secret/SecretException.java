// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.Locale;

/**
 * A secret is not available or is not on the device.
 *
 * <p>If the resolver failed, {@link #getCause()} is its exception. The message does not include the
 * text of the cause, because a resolver can repeat a part of the answer from the store. Thus do not
 * save the stack trace in a place that other people can read.
 */
public final class SecretException extends RuntimeException {
    private static final long serialVersionUID = 1L;

    /** Why the secret is not available, or why it is not on the device. */
    public enum Reason {
        /** The map has no secret with this name. */ UNKNOWN_SECRET,
        /** The map has no source with this name. */ UNKNOWN_SOURCE,
        /** The source does not permit this application to use this location. */ NOT_ALLOWED,
        /** The location has an empty, {@code .} or {@code ..} part. */ INVALID_LOCATION,
        /** The token has text that is not permitted. */ INVALID_TOKEN,
        /** The session has no resolver, or the agent has none for the kind of the source. */ NO_RESOLVER,
        /** The resolver does not have the secret. */ NOT_FOUND,
        /** The resolver threw an exception. */ RESOLVER_FAILED,
        /**
         * The value is empty, is not UTF-8 text or starts with {@code $M$}. BIG-IP reads empty text as
         * no password, and {@code $M$} as a value that it encrypted.
         */
        INVALID_VALUE,
        /** The driver did not send the change, for example because the object does not exist. */ NOT_WRITTEN,
        /** The device refused the change. */ REFUSED,
        /** The device possibly has the value. Read the object before you write again. */ UNCERTAIN,
        /** The device accepted the value, but the read after the write failed. */ UNCONFIRMED,
        /** The device shows the value as clear text. Replace the secret at its source. */ NOT_ENCRYPTED;

        /**
         * Returns the reason that the native library names. Only the packages of this binding use it.
         *
         * @param name name of the reason, in any case
         * @return the reason
         */
        public static Reason named(String name) { return valueOf(name.toUpperCase(Locale.ROOT)); }
    }

    /** Reason for the failure. */
    private final Reason reason;

    /**
     * Makes the exception. Only the packages of this binding use it.
     *
     * @param reason reason for the failure
     * @param message description of the failure
     * @param cause cause of the failure, or null
     */
    public SecretException(Reason reason, String message, Throwable cause) {
        super(message, cause);
        this.reason = reason;
    }

    /**
     * Returns the reason.
     * @return the reason
     */
    public Reason reason() { return reason; }
}

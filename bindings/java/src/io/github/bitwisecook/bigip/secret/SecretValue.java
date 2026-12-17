// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Objects;

/**
 * Value of one secret. A {@link SecretResolver} makes it, and
 * {@link io.github.bitwisecook.bigip.adaptor.ReadSession#writeSecret ReadSession.writeSecret} closes
 * it after the write. If you get it from {@link SecretAgent#get}, use a {@code try} statement with
 * resources. You cannot serialise it, and its text does not show the secret.
 */
public final class SecretValue implements AutoCloseable {
    private byte[] data;

    private SecretValue(byte[] data) { this.data = Objects.requireNonNull(data, "data"); }

    /**
     * Uses an array without a copy. {@link #close()} overwrites it, so do not keep it.
     * @param data secret as UTF-8 text
     * @return the value
     */
    public static SecretValue of(byte[] data) { return new SecretValue(data); }

    /**
     * Copies a text. You cannot overwrite a string, so use {@link #of(byte[])} if the store gives
     * bytes.
     * @param text secret
     * @return the value
     */
    public static SecretValue of(String text) { return new SecretValue(text.getBytes(StandardCharsets.UTF_8)); }

    /**
     * Returns the bytes of the secret. {@link #close()} overwrites this array, so do not keep it.
     * @return the secret
     * @throws IllegalStateException if the value is closed
     */
    public byte[] reveal() {
        if (data == null) throw new IllegalStateException("The secret value is closed");
        return data;
    }

    /**
     * Returns the secret as text. You cannot overwrite a string, so use {@link #reveal()} if the
     * receiver accepts bytes.
     * @return the secret
     * @throws IllegalStateException if the value is closed
     */
    public String revealText() { return new String(reveal(), StandardCharsets.UTF_8); }

    /** Overwrites the secret. */
    @Override
    public void close() {
        if (data != null) Arrays.fill(data, (byte) 0);
        data = null;
    }

    /** Returns text that does not have the secret. */
    @Override
    public String toString() { return "SecretValue[hidden]"; }
}

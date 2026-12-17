// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.io.IOException;
import io.github.bitwisecook.bigip.secret.SecretState;
import io.github.bitwisecook.bigip.secret.SecretToken;

/** Writes the secrets of a session. Only the packages of this binding use it. */
public interface SessionWriter extends AutoCloseable {
    /**
     * Writes the value of a token to a field of an object.
     *
     * @param component tmsh component of the object
     * @param object full path of the object
     * @param field field that gets the value
     * @param token token of the secret
     * @return what the device shows after the write
     * @throws IOException if the write fails
     * @throws InterruptedException if another thread interrupts the write
     */
    SecretState write(String component, String object, String field, SecretToken token)
        throws IOException, InterruptedException;
    @Override void close();
}

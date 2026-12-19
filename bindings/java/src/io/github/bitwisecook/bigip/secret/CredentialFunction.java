// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.Optional;

/**
 * Gives the password of an account at each login. Give one to
 * {@link io.github.bitwisecook.bigip.adaptor.Providers#credentials(CredentialFunction)
 * Providers.credentials}. No connection and no driver holds a password, so a rotation needs no new
 * connection.
 *
 * <pre>{@code
 * var providers = Providers.inMemory()
 *     .credentials((authority, account) -> Optional.of(SecretValue.of(vault.password(authority, account))));
 * }</pre>
 */
@FunctionalInterface
public interface CredentialFunction {
    /**
     * Gives one password. The library calls this at each login, and clears the bytes of the value
     * after the login.
     *
     * @param authority authority of the connection, such as {@code bigip.example:443}
     * @param account account of the connection
     * @return the password, or empty if you do not have it: the login then fails with the code
     *     {@code bigip.credentials.failed}
     * @throws Exception if you cannot answer: the login fails in the same way
     */
    Optional<SecretValue> password(String authority, String account) throws Exception;
}

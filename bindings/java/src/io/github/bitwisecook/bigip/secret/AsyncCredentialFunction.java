// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.Optional;
import java.util.concurrent.CompletionStage;

/**
 * Gives the password of an account at each login, and returns a {@link CompletionStage}, for a
 * store client with callbacks. Give one to {@code Providers.asyncCredentials}. The rules of
 * {@link CredentialFunction} apply.
 */
@FunctionalInterface
public interface AsyncCredentialFunction {
    /**
     * Gives one password. Complete the stage with the value, with empty if you do not have it, or
     * with an exception if you cannot answer.
     *
     * @param authority authority of the connection
     * @param account account of the connection
     * @return the password
     */
    CompletionStage<Optional<SecretValue>> password(String authority, String account);
}

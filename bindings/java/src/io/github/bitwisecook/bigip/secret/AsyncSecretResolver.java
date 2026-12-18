// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.Optional;
import java.util.concurrent.CompletionStage;

/**
 * Gets secrets from one place, and returns a {@link CompletionStage}, for a store client with
 * callbacks. Give one to {@code Providers.secrets}. The rules of {@link SecretResolver} apply.
 */
@FunctionalInterface
public interface AsyncSecretResolver {
    /**
     * Gets one secret. Complete the stage with the value, with empty if this place does not have
     * the secret, or with an exception if this place cannot answer.
     *
     * @param lookup where the secret is
     * @return the value
     */
    CompletionStage<Optional<SecretValue>> resolve(SecretLookup lookup);
}

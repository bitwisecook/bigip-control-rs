// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.List;
import java.util.Optional;

/**
 * Asks other resolvers in order, and returns the first value.
 *
 * <p>It asks the next resolver only if one does not have the secret. A resolver that fails stops the
 * search, because the next one can have an old value.
 */
public final class ChainSecretResolver implements SecretResolver {
    private final List<SecretResolver> resolvers;

    /**
     * Makes a chain.
     * @param resolvers resolvers in order
     */
    public ChainSecretResolver(SecretResolver... resolvers) { this.resolvers = List.of(resolvers); }

    @Override
    public Optional<SecretValue> resolve(SecretLookup lookup) throws Exception {
        for (var resolver : resolvers) {
            var found = resolver.resolve(lookup);
            if (found.isPresent()) return found;
        }
        return Optional.empty();
    }
}

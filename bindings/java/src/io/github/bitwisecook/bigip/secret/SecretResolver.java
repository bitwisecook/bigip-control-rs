// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.Optional;

/**
 * Gets secrets from one place, such as a store or a file. Give one to
 * {@link io.github.bitwisecook.bigip.adaptor.Providers#secrets(SecretResolver) Providers.secrets}.
 * The driver gets each value from it just before the send.
 *
 * <p>For a store, write a resolver with the client library of that store. This one reads Vault with
 * Spring Vault:
 * <pre>{@code
 * record VaultSecretResolver(VaultVersionedKeyValueOperations vault) implements SecretResolver {
 *     public Optional<SecretValue> resolve(SecretLookup lookup) {
 *         var parts = lookup.location().split("#", 2);
 *         var version = lookup.version().map(Integer::valueOf).map(Version::from).orElse(Version.unversioned());
 *         return Optional.ofNullable(vault.get(parts[0], version))
 *             .map(Versioned::getData)
 *             .map(fields -> (String) fields.get(parts[1]))
 *             .map(SecretValue::of);
 *     }
 * }
 * }</pre>
 *
 * {@snippet file="secret/BigipWriteSecret.java"}
 */
@FunctionalInterface
public interface SecretResolver {
    /**
     * Gets one secret. The session calls this one time for each token in a change, immediately before
     * the write. Use a time limit for each request to the store.
     * @param lookup where the secret is
     * @return the value, or empty if this place does not have the secret
     * @throws Exception if this place cannot answer
     */
    Optional<SecretValue> resolve(SecretLookup lookup) throws Exception;
}

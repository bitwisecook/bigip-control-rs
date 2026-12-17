// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.Map;
import java.util.Optional;

/**
 * What a resolver needs to get one secret. Without a {@link SecretMap}, the location is the text of
 * the token, and the kind, the settings and the application are empty.
 *
 * @param location where the secret is, such as its path in a store or its name
 * @param source name of the source in the token or in the map, or empty text
 * @param version version to get. If it is empty, the store selects it
 * @param kind kind of the source in the map, such as {@code vault}
 * @param settings other fields of the source in the map, such as its address and role
 * @param application application that uses the secret
 */
public record SecretLookup(String location, String source, Optional<String> version, String kind,
                           Map<String, String> settings, String application) {
    /** Keeps an immutable copy of the settings. */
    public SecretLookup { settings = Map.copyOf(settings); }

    /**
     * Returns the lookup of a token without a map.
     * @param token secret
     * @return the text of the token
     */
    public static SecretLookup of(SecretToken token) {
        return new SecretLookup(token.secret(), token.source().orElse(""), token.version(), "", Map.of(), "");
    }

    /** Refuses a version, because to ignore it would write a different value without a message. */
    void refuseVersion() {
        if (version.isPresent()) throw new IllegalArgumentException("this resolver has no versions");
    }

    SecretToken token() {
        return new SecretToken(location, source.isEmpty() ? Optional.empty() : Optional.of(source), version);
    }
}

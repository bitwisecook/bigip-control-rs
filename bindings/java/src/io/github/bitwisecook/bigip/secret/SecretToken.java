// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.Objects;
import java.util.Optional;

/**
 * Says which secret a field uses, without its value. In the JSON of a manifest, write
 * {@code {"secret": "checkout-probe"}} in place of the value. The other fields have the same
 * names.
 *
 * @param secret name of the secret, or a location if there is a source
 * @param source name of the source with the location
 * @param version version of the secret. If it is empty, the store selects it
 */
public record SecretToken(String secret, Optional<String> source, Optional<String> version) {
    /** Makes sure that no field is null. */
    public SecretToken {
        Objects.requireNonNull(secret, "secret");
        Objects.requireNonNull(source, "source");
        Objects.requireNonNull(version, "version");
    }

    /**
     * Names a secret that the resolver of the session, or the map of the agent, has.
     * @param name name of the secret
     * @return the token
     */
    public static SecretToken named(String name) {
        return new SecretToken(name, Optional.empty(), Optional.empty());
    }

    /**
     * Gives the location of a secret in a source.
     * @param source name of the source
     * @param location location, such as {@code kv/shop/probe#password}, or the ARN of a secret in AWS
     * @return the token
     */
    public static SecretToken at(String source, String location) {
        return new SecretToken(location, Optional.of(source), Optional.empty());
    }

    /**
     * Selects one version.
     * @param version version
     * @return a token for this version
     */
    public SecretToken withVersion(String version) {
        return new SecretToken(secret, source, Optional.of(version));
    }

    /** Returns the token as text for people. */
    @Override
    public String toString() {
        return secret + source.map(name -> " in " + name).orElse("")
            + version.map(text -> " version " + text).orElse("");
    }
}

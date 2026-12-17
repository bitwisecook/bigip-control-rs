// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.Locale;
import java.util.Optional;

/**
 * Gets secrets from the environment variables of the program. The secret {@code checkout-probe} is in
 * {@code CHECKOUT_PROBE}, and {@code kv/shop/api#key} is in {@code KV_SHOP_API_KEY}.
 *
 * @param prefix text in front of each name, such as {@code BIGIP_}. Use one if a person that you do
 *     not trust can write the tokens
 */
public record EnvSecretResolver(String prefix) implements SecretResolver {
    /** Uses the names without a prefix. */
    public EnvSecretResolver() { this(""); }

    @Override
    public Optional<SecretValue> resolve(SecretLookup lookup) {
        lookup.refuseVersion();
        return Optional.ofNullable(System.getenv(variable(prefix, lookup.location()))).map(SecretValue::of);
    }

    static String variable(String prefix, String location) {
        return prefix + location.replaceAll("[^A-Za-z0-9]", "_").toUpperCase(Locale.ROOT);
    }
}

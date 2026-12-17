// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.HashMap;
import java.util.Map;
import java.util.Optional;

/**
 * Gets secrets from the arguments of the program.
 *
 * <p>The argument is {@code --secret NAME=VALUE} or {@code --secret=NAME=VALUE}. The name is the exact
 * text of the token. The last argument with a name wins, and {@code --} ends the arguments that this
 * reads.
 *
 * <p>Other users of the computer can see the arguments of a program, and a shell can keep them in its
 * history. Use this for a test, and a file or a store for other work.
 */
public final class ArgumentSecretResolver implements SecretResolver {
    private final Map<String, String> secrets = new HashMap<>();

    /**
     * Reads arguments.
     * @param arguments arguments of the {@code main} method
     * @throws IllegalArgumentException if an argument after {@code --secret} is not correct
     */
    public ArgumentSecretResolver(String... arguments) {
        for (int index = 0; index < arguments.length && !arguments[index].equals("--"); index++) {
            String pair;
            if (arguments[index].startsWith("--secret=")) pair = arguments[index].substring(9);
            else if (!arguments[index].equals("--secret")) continue;
            else pair = ++index < arguments.length ? arguments[index] : "";
            int equals = pair.indexOf('=');
            if (equals < 1) throw new IllegalArgumentException("an argument after --secret must have the form NAME=VALUE");
            secrets.put(pair.substring(0, equals), pair.substring(equals + 1));
        }
    }

    @Override
    public Optional<SecretValue> resolve(SecretLookup lookup) {
        lookup.refuseVersion();
        return Optional.ofNullable(secrets.get(lookup.location())).map(SecretValue::of);
    }
}

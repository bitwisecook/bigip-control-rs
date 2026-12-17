// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Map;
import java.util.Optional;
import java.util.function.Function;

/**
 * Gets secrets from a file with one {@code name=value} on each line. It reads the file for each
 * secret. Make sure that only your account can read the file.
 *
 * <p>The name is the exact text of the token, such as {@code checkout-probe} or
 * {@code kv/shop/api#key}. The value is all the text after the first {@code =}, without the spaces at
 * its start and end. Quotes have no special meaning. An empty line and a line that starts with
 * {@code #} have no effect. The last line with a name wins.
 *
 * @param path path of the file
 */
public record KeyValueSecretResolver(Path path) implements SecretResolver {
    @Override
    public Optional<SecretValue> resolve(SecretLookup lookup) throws IOException {
        lookup.refuseVersion();
        return find(path, lookup.location(), KeyValueSecretResolver::readLine);
    }

    /**
     * Returns the last value for a name. Each line must be correct, so that a mistake in the file is
     * not the same as an absent secret.
     */
    static Optional<SecretValue> find(Path path, String name, Function<String, Optional<Map.Entry<String, String>>> read)
        throws IOException {
        String found = null;
        int number = 0;
        for (var line : Files.readAllLines(path)) {
            number++;
            var text = line.strip();
            if (text.isEmpty() || text.startsWith("#")) continue;
            var pair = read.apply(text).filter(entry -> !entry.getKey().isEmpty());
            if (pair.isEmpty()) throw new IOException("line " + number + " is not a name, = and a value");
            if (pair.get().getKey().equals(name)) found = pair.get().getValue();
        }
        return Optional.ofNullable(found).map(SecretValue::of);
    }

    static Optional<Map.Entry<String, String>> readLine(String line) {
        int equals = line.indexOf('=');
        return equals < 0 ? Optional.empty()
            : Optional.of(Map.entry(line.substring(0, equals).stripTrailing(), line.substring(equals + 1).strip()));
    }
}

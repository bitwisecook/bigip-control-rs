// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.io.IOException;
import java.nio.file.Path;
import java.util.Map;
import java.util.Optional;

/**
 * Gets secrets from a {@code .env} file. The names are the same as for {@link EnvSecretResolver}. It
 * reads the file for each secret. Make sure that only your account can read the file.
 *
 * <p>A line is {@code NAME=value}, also after {@code export}. A {@code #} starts a comment at the
 * start of a line or after a space. Text in {@code '} is used as it is. Text in {@code "} can have
 * {@code \n}, {@code \r}, {@code \t}, {@code \"}, {@code \\} and {@code \$}. A {@code $} has no
 * special meaning, and a value is always on one line. The last line with a name wins.
 *
 * @param path path of the file
 * @param prefix text in front of each name, such as {@code BIGIP_}
 */
public record DotEnvSecretResolver(Path path, String prefix) implements SecretResolver {
    /** Reads the file {@code .env} in the current directory. */
    public DotEnvSecretResolver() { this(Path.of(".env")); }

    /**
     * Uses the names without a prefix.
     * @param path path of the file
     */
    public DotEnvSecretResolver(Path path) { this(path, ""); }

    @Override
    public Optional<SecretValue> resolve(SecretLookup lookup) throws IOException {
        lookup.refuseVersion();
        return KeyValueSecretResolver.find(path, EnvSecretResolver.variable(prefix, lookup.location()),
            DotEnvSecretResolver::readLine);
    }

    private static Optional<Map.Entry<String, String>> readLine(String line) {
        var pair = KeyValueSecretResolver.readLine(line.startsWith("export ") ? line.substring(7) : line);
        return pair.flatMap(entry -> readValue(entry.getValue()).map(value -> Map.entry(entry.getKey(), value)));
    }

    /** Removes the quotes and the comment. Returns empty if the text after a quote is not correct. */
    private static Optional<String> readValue(String text) {
        if (text.startsWith("'")) {
            int end = text.indexOf('\'', 1);
            return end < 0 || !isComment(text.substring(end + 1)) ? Optional.empty() : Optional.of(text.substring(1, end));
        }
        if (text.startsWith("\"")) return unquote(text);
        for (int at = text.indexOf('#'); at >= 0; at = text.indexOf('#', at + 1)) {
            if (at == 0 || Character.isWhitespace(text.charAt(at - 1))) return Optional.of(text.substring(0, at).strip());
        }
        return Optional.of(text);
    }

    private static Optional<String> unquote(String text) {
        var value = new StringBuilder();
        for (int at = 1; at < text.length(); at++) {
            char character = text.charAt(at);
            if (character == '"') {
                return isComment(text.substring(at + 1)) ? Optional.of(value.toString()) : Optional.empty();
            }
            if (character == '\\' && at + 1 < text.length()) {
                character = text.charAt(++at);
                switch (character) {
                    case 'n' -> character = '\n';
                    case 'r' -> character = '\r';
                    case 't' -> character = '\t';
                    case '"', '\\', '$' -> { }
                    default -> value.append('\\');
                }
            }
            value.append(character);
        }
        return Optional.empty();
    }

    private static boolean isComment(String rest) {
        var text = rest.strip();
        return text.isEmpty() || text.startsWith("#");
    }
}

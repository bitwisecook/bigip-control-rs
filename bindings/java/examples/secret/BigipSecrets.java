// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.secret.SecretAgent;
import io.github.bitwisecook.bigip.secret.SecretException;
import io.github.bitwisecook.bigip.secret.SecretLookup;
import io.github.bitwisecook.bigip.secret.SecretMap;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.secret.SecretValue;

/**
 * Makes sure that an agent can supply the secrets of a plan. The program reads a map of secrets and a
 * manifest. It does not connect to a device, and it never shows the value of a secret.
 */
public class BigipSecrets {
    /**
     * Reads a secret that another program, such as Vault Agent, writes to a file. An empty result means
     * that this source does not have the secret. The array of a secret does not stay in memory.
     */
    private static Optional<SecretValue> mountedFile(SecretLookup lookup) throws IOException {
        var path = Path.of(lookup.settings().get("directory"), lookup.location());
        if (!Files.isRegularFile(path)) return Optional.empty();
        var bytes = Files.readAllBytes(path);
        if (bytes.length == 0 || bytes[bytes.length - 1] != '\n') return Optional.of(SecretValue.of(bytes));
        var secret = Arrays.copyOf(bytes, bytes.length - 1);
        Arrays.fill(bytes, (byte) 0);
        return Optional.of(SecretValue.of(secret));
    }

    /** Returns the size of a secret, or the reason why the agent refused it. */
    private static String answer(SecretAgent agent, String application, SecretToken token) {
        try (var value = agent.get(application, token)) {
            return value.reveal().length + " bytes";
        } catch (SecretException error) {
            return error.reason().name().toLowerCase(Locale.ROOT);
        }
    }

    public static void main(String[] args) {
        if (args.length != 2) {
            System.err.println("usage: BigipSecrets agent.toml manifest.json");
            System.exit(2);
        }
        try {
            // The map tells where each secret is, and which application can use it. Give the agent a
            // resolver for each kind of source in the map.
            var map = SecretMap.parse(Files.readString(Path.of(args[0])));
            var agent = new SecretAgent(map, Map.of("file", BigipSecrets::mountedFile));
            // Read which secrets the manifest needs on each device. The manifest has only their names.
            var secrets = Estate.secrets(Path.of(args[1]));
            // Ask the agent for each secret, with the permissions of the application.
            secrets.authorities().forEach((authority, tokens) -> {
                for (var token : tokens) {
                    System.out.println(authority + " " + token + " " + answer(agent, secrets.application(), token));
                }
            });
        } catch (IOException | IllegalArgumentException error) {
            System.err.println(error.getMessage());
            System.exit(1);
        }
    }
}

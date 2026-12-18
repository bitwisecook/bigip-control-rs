// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import static java.nio.charset.StandardCharsets.UTF_8;

import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.util.Arrays;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.secret.SecretException.Reason;

/**
 * Secret map with a resolver for each kind of source.
 *
 * <p>Use it in an agent that serves the plans of more than one application. The map gives a name to
 * each secret, and says which application can use it. Then give the adaptor the resolver for one
 * application:
 * <pre>{@code
 * var map = SecretMap.parse(Files.readString(Path.of("agent.toml")));
 * var agent = new SecretAgent(map, Map.of("vault", new VaultSecretResolver(vault)));
 * agent.check("shop", token); // before the first write
 * var providers = Providers.inMemory().secrets(agent.forApplication("shop"));
 * try (var adaptor = Adaptor.open(Map.of("east-a", Profile.driver(driver)), providers);
 *      var tx = adaptor.device("east-a").transaction()) {
 *     tx.secret(adaptor.device("east-a").key("ltm/monitor/http", "/Common/probe"), List.of("password"), token);
 *     tx.load();
 *     tx.commit();
 * }
 * }</pre>
 *
 * <p>If more than one thread uses the agent, the resolvers must permit this.
 *
 * {@snippet file="secret/BigipSecrets.java"}
 */
public final class SecretAgent {
    private final SecretMap map;
    private final Map<String, SecretResolver> resolvers;

    /**
     * Makes an agent.
     * @param map secret map
     * @param resolvers resolver for each kind of source, such as {@code vault}
     */
    public SecretAgent(SecretMap map, Map<String, ? extends SecretResolver> resolvers) {
        this.map = Objects.requireNonNull(map, "map");
        this.resolvers = Map.copyOf(resolvers);
    }

    /**
     * Returns the secret map.
     * @return the map
     */
    public SecretMap map() { return map; }

    /**
     * Returns the resolver for the session that writes for one application.
     * @param application application that uses the secrets
     * @return the resolver
     */
    public SecretResolver forApplication(String application) {
        Objects.requireNonNull(application, "application");
        return lookup -> {
            try {
                return Optional.of(get(application, lookup.token()));
            } catch (SecretException failure) {
                if (failure.reason() == Reason.NOT_FOUND) return Optional.empty();
                throw failure;
            }
        };
    }

    /**
     * Makes sure that the agent can supply a secret now. It gets the value and discards it,
     * because only a read shows that the source gives the secret.
     * @param application application that uses the secret
     * @param token secret
     * @throws SecretException if the agent cannot supply the secret
     */
    public void check(String application, SecretToken token) { get(application, token).close(); }

    /**
     * Gets the value of a secret. A session that has a resolver from {@link #forApplication} calls
     * this itself. If you call it, close the value after the write.
     * @param application application that uses the secret
     * @param token secret
     * @return the value
     * @throws SecretException if the agent cannot supply the secret
     */
    public SecretValue get(String application, SecretToken token) {
        var lookup = map.lookup(application, token);
        var resolver = resolvers.get(lookup.kind());
        if (resolver == null) {
            throw new SecretException(Reason.NO_RESOLVER,
                token + " needs a secret resolver for the kind " + lookup.kind(), null);
        }
        return ask(resolver, lookup, token);
    }

    /**
     * Gets a value, and refuses one that BIG-IP would not read as a secret. Only the packages of this binding use it.
     *
     * @param resolver resolver that has the value
     * @param lookup location of the value
     * @param token token of the secret
     * @return the value
     * @throws SecretException if the value is not available or not valid
     */
    public static SecretValue ask(SecretResolver resolver, SecretLookup lookup, SecretToken token) {
        Optional<SecretValue> found;
        boolean valid;
        try {
            found = resolver.resolve(lookup);
            valid = found.isPresent() && isValid(found.get().reveal());
        } catch (SecretException failure) {
            // An agent is also a resolver, and its exception already has a reason.
            throw failure;
        } catch (Exception cause) {
            if (cause instanceof InterruptedException) Thread.currentThread().interrupt();
            throw new SecretException(Reason.RESOLVER_FAILED, "the secret resolver failed for " + token, cause);
        }
        var value = found.orElseThrow(() ->
            new SecretException(Reason.NOT_FOUND, "the secret resolver does not have " + token, null));
        if (valid) return value;
        value.close();
        throw new SecretException(Reason.INVALID_VALUE,
            "the value for " + token + " is empty, is not text or starts with $M$", null);
    }

    private static boolean isValid(byte[] data) {
        if (data.length == 0 || data.length > 2 && data[0] == '$' && data[1] == 'M' && data[2] == '$') return false;
        try {
            Arrays.fill(UTF_8.newDecoder().decode(ByteBuffer.wrap(data)).array(), '\0');
            return true;
        } catch (CharacterCodingException notText) {
            return false;
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.secret;

import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.TreeMap;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.secret.SecretException.Reason;

/**
 * Says where an agent gets each secret, and which application can use it. You maintain the map on
 * the agent. It has no secret value. See {@link SecretAgent} for an example.
 */
public final class SecretMap {
    private final String json;
    private final byte[] text;
    private final Map<String, String> sources;
    private final List<String> names;

    private SecretMap(byte[] text, byte[][] fields) {
        this.text = text;
        json = NativeText.decode(fields[0]);
        // The names of the secrets come after the null.
        int end = Arrays.asList(fields).indexOf(null);
        var kinds = new TreeMap<String, String>();
        for (int index = 1; index < end; index += 2) {
            kinds.put(NativeText.decode(fields[index]), NativeText.decode(fields[index + 1]));
        }
        sources = Map.copyOf(kinds);
        names = Arrays.stream(fields, end + 1, fields.length).map(NativeText::decode).toList();
    }

    /**
     * Reads a map from TOML text.
     * @param toml text of the map
     * @return the map
     * @throws IllegalArgumentException if the map is not correct. The message does not repeat the
     *     text, because the text can have a secret in the wrong place
     */
    public static SecretMap parse(String toml) {
        var text = NativeText.encode(toml, "secret map");
        return new SecretMap(text, Native.parse(text));
    }

    /**
     * Returns the kind of each source, by the name of the source.
     * @return immutable map
     */
    public Map<String, String> sources() { return sources; }

    /**
     * Returns the names that a token can use without a source.
     * @return immutable list
     */
    public List<String> names() { return names; }

    /**
     * Returns the map as a JSON object. Put it in the {@code agents} object of a fixture document,
     * with the name of its authority. The checks then refuse a secret that this agent does not
     * supply.
     * @return JSON object
     */
    public String json() { return json; }

    /**
     * Finds the source and the location of a token. It does not connect to the source.
     * @param application application that uses the secret
     * @param token secret
     * @return source and location
     * @throws SecretException if the map does not permit the lookup
     */
    public SecretLookup lookup(String application, SecretToken token) {
        var fields = Native.lookup(text, NativeText.encode(application, "application"),
            NativeText.encode(token.secret(), "secret"), encode(token.source(), "source"),
            encode(token.version(), "version"));
        var settings = new TreeMap<String, String>();
        for (int index = 5; index < fields.length; index += 2) {
            settings.put(NativeText.decode(fields[index]), NativeText.decode(fields[index + 1]));
        }
        return new SecretLookup(NativeText.decode(fields[2]), NativeText.decode(fields[0]),
            Optional.ofNullable(fields[3]).map(NativeText::decode), NativeText.decode(fields[1]), settings,
            NativeText.decode(fields[4]));
    }

    private static byte[] encode(Optional<String> text, String argument) {
        return text.map(value -> NativeText.encode(value, argument)).orElse(null);
    }

    private static final class Native {
        static { NativeLibrary.load(); }

        // The JSON, the name and the kind of each source, null, and the name of each secret.
        private static native byte[][] parse(byte[] text);

        // The source, the kind, the location, the version or null, the application, and the name
        // and the value of each setting.
        private static native byte[][] lookup(byte[] text, byte[] application, byte[] secret, byte[] source,
                                              byte[] version);

        private static void fail(byte[] message) {
            throw new IllegalArgumentException(message == null ? "Cannot read the secret map" : NativeText.decode(message));
        }

        private static void refuse(byte[] reason, byte[] message) {
            if (reason == null) throw new IllegalArgumentException("Invalid secret request");
            throw new SecretException(Reason.named(NativeText.decode(reason)),
                message == null ? "Cannot find the secret" : NativeText.decode(message), null);
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import static java.nio.charset.StandardCharsets.UTF_8;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.Locale;
import java.util.Optional;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import io.github.bitwisecook.bigip.Client;
import io.github.bitwisecook.bigip.secret.SecretAgent;
import io.github.bitwisecook.bigip.secret.SecretException.Reason;
import io.github.bitwisecook.bigip.secret.SecretException;
import io.github.bitwisecook.bigip.secret.SecretLookup;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.secret.SecretState;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.transport.SessionWriter;

/**
 * Writes secrets over a connection of its own, because the native session can only read. The
 * bigip-control-bridge program makes the connection, and gets the value on its standard input.
 */
final class SecretWriter implements SessionWriter {
    private static final Client BRIDGE = new Client("bigip-control-bridge");
    private static final Pattern REASON = Pattern.compile("\"secret\":\\{[^}]*\"reason\":\"(\\w+)\"");
    private static final Pattern ESCAPE = Pattern.compile("\\\\(?:u(\\p{XDigit}{4})|(.))");

    private final SecretResolver secrets;
    private final byte[] driver;

    private SecretWriter(SecretResolver secrets, String driver) {
        this.secrets = secrets;
        this.driver = driver.getBytes(UTF_8);
    }

    static SecretWriter rest(SecretResolver secrets, String host, String username, String password, int port,
                             boolean verifyTls) {
        return new SecretWriter(secrets, "{\"kind\":\"rest\",\"verify_tls\":" + verifyTls
            + connection(host, username, password, port) + '}');
    }

    static SecretWriter ssh(SecretResolver secrets, String host, String username, String password, Path knownHosts,
                            int port) {
        return new SecretWriter(secrets, "{\"kind\":\"ssh\",\"known_hosts\":" + quote(knownHosts.toString())
            + connection(host, username, password, port) + '}');
    }

    private static String connection(String host, String username, String password, int port) {
        return ",\"host\":" + quote(host) + ",\"username\":" + quote(username) + ",\"password\":" + quote(password)
            + ",\"port\":" + port;
    }

    @Override
    public SecretState write(String component, String object, String field, SecretToken token)
        throws IOException, InterruptedException {
        var start = "{\"version\":1,\"operation\":\"secret_write\",\"input\":{\"target\":{\"component\":" + quote(component)
            + ",\"object\":" + quote(object) + ",\"field\":" + quote(field) + "},\"token\":{\"secret\":" + quote(token.secret())
            + token.source().map(source -> ",\"source\":" + quote(source)).orElse("")
            + token.version().map(version -> ",\"version\":" + quote(version)).orElse("") + "},\"driver\":";
        String reply;
        try (var value = SecretAgent.ask(secrets, SecretLookup.of(token), token)) {
            var text = quote(value.reveal());
            try {
                reply = BRIDGE.run(start.getBytes(UTF_8), driver, ",\"value\":".getBytes(UTF_8), text, "}}".getBytes(UTF_8));
            } finally {
                Arrays.fill(text, (byte) 0);
            }
        }
        return read(reply);
    }

    private static SecretState read(String reply) throws IOException {
        var message = field(reply, "message");
        if (message.isPresent()) {
            var reason = REASON.matcher(reply);
            if (reason.find()) throw new SecretException(Reason.named(reason.group(1)), message.get(), null);
            throw new IOException(message.get());
        }
        return SecretState.valueOf(field(reply, "state")
            .orElseThrow(() -> new IOException("The reply of bigip-control-bridge is not correct"))
            .toUpperCase(Locale.ROOT));
    }

    /** Finds a text in compact JSON. In the text of another field, the quotes have a backslash. */
    private static Optional<String> field(String json, String name) {
        var found = Pattern.compile("\"" + name + "\":\"([^\"\\\\]*+(?:\\\\.[^\"\\\\]*+)*+)\"").matcher(json);
        if (!found.find()) return Optional.empty();
        return Optional.of(ESCAPE.matcher(found.group(1)).replaceAll(escape -> Matcher.quoteReplacement(
            escape.group(1) != null ? Character.toString(Integer.parseInt(escape.group(1), 16)) : switch (escape.group(2)) {
                case "b" -> "\b";
                case "f" -> "\f";
                case "n" -> "\n";
                case "r" -> "\r";
                case "t" -> "\t";
                default -> escape.group(2);
            })));
    }

    private static String quote(String text) { return new String(quote(text.getBytes(UTF_8)), UTF_8); }

    /** Returns a JSON string, and leaves no other copy of the text in memory. */
    private static byte[] quote(byte[] text) {
        var output = ByteBuffer.allocate(6 * text.length + 2).put((byte) '"');
        for (byte unit : text) {
            if (unit >= 0 && unit < ' ') {
                output.put(String.format("\\u%04x", unit).getBytes(UTF_8));
            } else {
                if (unit == '"' || unit == '\\') output.put((byte) '\\');
                output.put(unit);
            }
        }
        output.put((byte) '"');
        var quoted = Arrays.copyOf(output.array(), output.position());
        Arrays.fill(output.array(), (byte) 0);
        return quoted;
    }

    /** Overwrites the password of the device. */
    @Override
    public void close() { Arrays.fill(driver, (byte) 0); }
}

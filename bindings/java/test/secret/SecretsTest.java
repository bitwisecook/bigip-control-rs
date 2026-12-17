// SPDX-License-Identifier: MIT

import static java.nio.charset.StandardCharsets.UTF_8;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import io.github.bitwisecook.bigip.secret.ArgumentSecretResolver;
import io.github.bitwisecook.bigip.secret.ChainSecretResolver;
import io.github.bitwisecook.bigip.secret.DotEnvSecretResolver;
import io.github.bitwisecook.bigip.secret.EnvSecretResolver;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.secret.KeyValueSecretResolver;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.secret.SecretAgent;
import io.github.bitwisecook.bigip.secret.SecretException;
import io.github.bitwisecook.bigip.secret.SecretException.Reason;
import io.github.bitwisecook.bigip.secret.SecretLookup;
import io.github.bitwisecook.bigip.secret.SecretMap;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.secret.SecretValue;

public class SecretsTest {
    private static final String SECRET = "sentinel-hunter2";
    private static final String TOML = """
        [sources.vault-prod]
        kind = "vault"
        address = "https://vault.shop.example:8200"
        allow = [{ application = "checkout", locations = ["kv/shop/*"] }]
        [secrets.checkout-probe]
        source = "vault-prod"
        secret = "kv/shop/probe#password"
        version = "3"
        """;
    private static final SecretToken PROBE = SecretToken.named("checkout-probe");

    private interface Call { void run() throws Exception; }

    private static <T extends Exception> T fails(Class<T> type, Call call) {
        try {
            call.run();
        } catch (Exception error) {
            if (!type.isInstance(error)) throw new AssertionError("expected " + type, error);
            assert !String.valueOf(error.getMessage()).contains("sentinel");
            return type.cast(error);
        }
        throw new AssertionError("expected " + type);
    }

    private static SecretException refuses(Reason reason, Call call) {
        var error = fails(SecretException.class, call);
        assert error.reason() == reason : error.reason();
        return error;
    }

    private static void rejects(Call call) { fails(IllegalArgumentException.class, call); }

    private static SecretAgent agent(SecretResolver resolver) {
        return new SecretAgent(SecretMap.parse(TOML), Map.of("vault", resolver));
    }

    private static SecretResolver answers(String text) { return lookup -> Optional.of(SecretValue.of(text)); }

    private static Optional<String> find(SecretResolver resolver, String location) throws Exception {
        return resolver.resolve(SecretLookup.of(SecretToken.named(location))).map(SecretValue::revealText);
    }

    private static void finds(SecretResolver resolver, Object expected) throws Exception {
        assert !object(expected).isEmpty();
        for (var entry : object(expected).entrySet()) {
            var found = find(resolver, entry.getKey());
            assert found.equals(Optional.ofNullable(entry.getValue())) : entry.getKey() + " " + found;
        }
        rejects(() -> resolver.resolve(SecretLookup.of(SecretToken.named("plain").withVersion("2"))));
    }

    /** Reads JSON that has only objects, lists, texts and null. */
    private static final class Json {
        private final Matcher tokens;
        private String token;

        Json(String text) {
            tokens = Pattern.compile("[\\[\\]{}]|null|\"(?:[^\"\\\\]|\\\\.)*\"").matcher(text);
            next();
        }

        private void next() { token = tokens.find() ? tokens.group() : ""; }

        Object read() {
            var start = token;
            next();
            if (start.equals("null")) return null;
            if (start.startsWith("\"")) return start.substring(1, start.length() - 1).translateEscapes();
            var fields = new LinkedHashMap<String, Object>();
            var items = new ArrayList<Object>();
            while (!token.equals("}") && !token.equals("]")) {
                if (start.equals("{")) fields.put((String) read(), read());
                else items.add(read());
            }
            next();
            return start.equals("{") ? fields : items;
        }
    }

    @SuppressWarnings("unchecked")
    private static Map<String, Object> object(Object value) { return (Map<String, Object>) value; }

    private static String[] texts(Object value) { return ((List<?>) value).toArray(String[]::new); }

    private static void checkResolvers(Path files) throws Exception {
        var expected = object(new Json(Files.readString(files.resolve("expected.json"))).read());
        finds(new DotEnvSecretResolver(files.resolve("example.env")), expected.get("example.env"));
        finds(new KeyValueSecretResolver(files.resolve("example.properties")), expected.get("example.properties"));
        finds(new DotEnvSecretResolver(files.resolve("example.env"), "KV_"), Map.of("shop-api-key", "sentinel-path"));
        for (var failure : object(expected.get("failures")).entrySet()) {
            var file = files.resolve(failure.getKey());
            var resolver = failure.getKey().endsWith(".env") ? new DotEnvSecretResolver(file) : new KeyValueSecretResolver(file);
            var error = fails(IOException.class, () -> find(resolver, "good"));
            assert error.getMessage().startsWith((String) failure.getValue()) : error;
        }
        fails(NoSuchFileException.class, () -> find(new KeyValueSecretResolver(files.resolve("absent")), "good"));

        var arguments = object(expected.get("arguments"));
        var given = new ArgumentSecretResolver(texts(arguments.get("given")));
        finds(given, arguments.get("expected"));
        assert !given.toString().contains("sentinel");
        for (var refused : (List<?>) arguments.get("refused")) rejects(() -> new ArgumentSecretResolver(texts(refused)));

        // Java cannot change its own environment, so another process reads it.
        var variables = object(expected.get("environment"));
        var command = new ArrayList<>(List.of(ProcessHandle.current().info().command().orElseThrow(), "-ea",
            "-cp", System.getProperty("java.class.path"), "SecretsTest", "--environment"));
        command.addAll(variables.keySet());
        var child = new ProcessBuilder(command).inheritIO();
        for (var variable : variables.values()) {
            child.environment().put((String) variable, SECRET);
            child.environment().put("BIGIP_" + variable, "prefixed");
        }
        assert child.start().waitFor() == 0;

        var pairs = new KeyValueSecretResolver(files.resolve("example.properties"));
        var chain = new ChainSecretResolver(pairs, answers("last"));
        assert find(chain, "equals").equals(Optional.of("sentinel=one=two"));
        assert find(chain, "absent").equals(Optional.of("last"));
        assert find(new ChainSecretResolver(), "absent").isEmpty();
        var broken = new ChainSecretResolver(new KeyValueSecretResolver(files.resolve("no-name.properties")), answers("last"));
        fails(IOException.class, () -> find(broken, "absent"));
    }

    private static void checkEnvironment(String[] locations) throws Exception {
        for (var location : locations) {
            finds(new EnvSecretResolver(), Map.of(location, SECRET));
            finds(new EnvSecretResolver("BIGIP_"), Map.of(location, "prefixed"));
            assert find(new EnvSecretResolver(), location + "-absent").isEmpty();
        }
    }

    /** An SSH session opens no connection before the first read. */
    private static void checkSession() throws Exception {
        var hosts = Path.of("absent-known-hosts");
        try (var session = ReadSession.openSsh("127.0.0.1", "deploy", "fixture", hosts, 1)) {
            refuses(Reason.NO_RESOLVER, () -> session.writeSecret("ltm monitor http", "/Common/probe", "password", PROBE));
        }
        var given = SECRET.getBytes(UTF_8);
        var lookups = new ArrayList<SecretLookup>();
        var opened = ReadSession.openSsh("127.0.0.1", "deploy", "fixture", hosts, 1, lookup -> {
            lookups.add(lookup);
            return switch (lookups.size()) {
                case 1 -> Optional.empty();
                case 2 -> throw new IOException(SECRET);
                default -> Optional.of(SecretValue.of(given));
            };
        });
        try (opened) {
            assert !opened.toString().contains("fixture");
            refuses(Reason.NOT_FOUND, () -> opened.writeSecret("ltm monitor http", "/Common/probe", "password", PROBE));
            var failed = refuses(Reason.RESOLVER_FAILED,
                () -> opened.writeSecret("ltm monitor http", "/Common/probe", "password", PROBE));
            assert failed.getCause() instanceof IOException;
            fails(Exception.class, () -> opened.writeSecret("ltm monitor http", "/Common/probe", "password", PROBE));
            assert Arrays.equals(given, new byte[given.length]);
            var lookup = new SecretLookup("checkout-probe", "", Optional.empty(), "", Map.of(), "");
            assert lookups.equals(List.of(lookup, lookup, lookup));
        }
        fails(IllegalStateException.class,
            () -> opened.writeSecret("ltm monitor http", "/Common/probe", "password", PROBE));
    }

    public static void main(String[] args) throws Exception {
        if (args[0].equals("--environment")) {
            checkEnvironment(Arrays.copyOfRange(args, 1, args.length));
            return;
        }
        checkResolvers(Path.of(args[0]).resolveSibling("../secrets"));
        checkSession();

        var direct = SecretToken.at("vault-prod", "kv/shop/other").withVersion("12");
        assert direct.toString().equals("kv/shop/other in vault-prod version 12");

        var map = SecretMap.parse(TOML);
        assert map.sources().equals(Map.of("vault-prod", "vault")) && map.names().equals(List.of("checkout-probe"));
        assert map.json().contains("\"kv/shop/*\"");
        var lookup = map.lookup("checkout", PROBE);
        assert lookup.source().equals("vault-prod") && lookup.kind().equals("vault");
        assert lookup.location().equals("kv/shop/probe#password") && lookup.version().equals(Optional.of("3"));
        assert lookup.settings().equals(Map.of("address", "https://vault.shop.example:8200"));
        assert lookup.application().equals("checkout");
        assert map.lookup("checkout", direct).version().equals(Optional.of("12"));
        assert map.lookup("checkout", SecretToken.at("vault-prod", "kv/shop/é")).version().isEmpty();
        assert SecretMap.parse("").names().isEmpty();
        rejects(() -> SecretMap.parse("token = " + SECRET));
        rejects(() -> SecretMap.parse(TOML + "password = \"" + SECRET + '"'));
        rejects(() -> SecretMap.parse("\0" + SECRET));
        rejects(() -> Estate.secrets(("{\"application\": \"" + SECRET + "\"}").getBytes(UTF_8)));

        refuses(Reason.NOT_ALLOWED, () -> map.lookup("bank", PROBE));
        refuses(Reason.UNKNOWN_SECRET, () -> map.lookup("checkout", SecretToken.named("other")));
        refuses(Reason.UNKNOWN_SOURCE, () -> map.lookup("checkout", SecretToken.at("other", "kv")));
        refuses(Reason.INVALID_LOCATION, () -> map.lookup("checkout", SecretToken.at("vault-prod", "kv/shop/../a")));
        refuses(Reason.INVALID_TOKEN, () -> map.lookup("checkout", SecretToken.named(SECRET + "!")));

        var given = SECRET.getBytes(UTF_8);
        var value = agent(request -> Optional.of(SecretValue.of(given))).get("checkout", PROBE);
        assert value.revealText().equals(SECRET) && value.reveal() == given;
        assert value.toString().equals("SecretValue[hidden]");
        value.close();
        value.close();
        assert Arrays.equals(given, new byte[given.length]);
        try {
            value.reveal();
            throw new AssertionError("a closed value was available");
        } catch (IllegalStateException expected) {
            assert expected.getMessage().contains("closed");
        }

        agent(answers(SECRET)).check("checkout", PROBE);
        for (var answer : new byte[][] {new byte[0], ("$M$ab$" + SECRET).getBytes(UTF_8), {(byte) 0xff}}) {
            refuses(Reason.INVALID_VALUE,
                () -> agent(request -> Optional.of(SecretValue.of(answer))).check("checkout", PROBE));
        }
        refuses(Reason.NOT_FOUND, () -> agent(request -> Optional.empty()).check("checkout", PROBE));
        refuses(Reason.NO_RESOLVER, () -> new SecretAgent(map, Map.of()).check("checkout", PROBE));
        refuses(Reason.RESOLVER_FAILED, () -> agent(request -> null).check("checkout", PROBE));
        var failed = refuses(Reason.RESOLVER_FAILED, () -> agent(request -> {
            throw new InterruptedException(SECRET);
        }).check("checkout", PROBE));
        assert failed.getCause() instanceof InterruptedException && Thread.interrupted();

        // The agent is also the resolver of a session, and its exceptions keep their reasons.
        var echo = agent(request -> Optional.of(SecretValue.of(request.location() + " " + request.version().orElse(""))));
        assert find(echo.forApplication("checkout"), "checkout-probe").equals(Optional.of("kv/shop/probe#password 3"));
        var found = echo.forApplication("checkout").resolve(SecretLookup.of(direct)).orElseThrow();
        assert found.revealText().equals("kv/shop/other 12");
        refuses(Reason.NOT_ALLOWED, () -> find(echo.forApplication("bank"), "checkout-probe"));
        var empty = agent(request -> Optional.empty()).forApplication("checkout");
        assert find(new ChainSecretResolver(empty, answers("last")), "checkout-probe").equals(Optional.of("last"));
    }
}

// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse.BodyHandlers;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyStore;
import java.security.cert.CertificateFactory;
import java.time.Duration;
import java.util.Base64;
import java.util.List;
import java.util.Map;
import javax.net.ssl.SSLContext;
import javax.net.ssl.TrustManagerFactory;
import io.github.bitwisecook.bigip.secret.EnvSecretResolver;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;
import io.github.bitwisecook.bigip.secret.SecretToken;

/** Reads a pool and writes a secret through an exchange that uses the HTTP client of the JDK. */
public class BigipDriver {
    /** An exchange for one device. The client does not follow a redirect. */
    record JdkExchange(HttpClient client, URI origin, String authorization) implements Exchange {
        @Override
        public RestResponse send(RestRequest request) throws IOException, InterruptedException {
            var target = URI.create(request.target());
            if (!request.target().startsWith("/") || target.isAbsolute()
                    || target.getRawAuthority() != null || target.getRawFragment() != null) {
                throw new IOException("BIG-IP request target must be an origin-relative path");
            }
            var message = HttpRequest.newBuilder(origin.resolve(target))
                .method(request.method(), BodyPublishers.ofByteArray(request.body()))
                .timeout(Duration.ofSeconds(30));
            request.headers().forEach((name, values) -> values.forEach(value -> message.header(name, value)));
            message.header("Authorization", authorization).header("User-Agent", "shop-release/1");
            var response = client.send(message.build(), BodyHandlers.ofByteArray());
            return RestResponse.of(response.statusCode(), response.headers().map(), response.body());
        }

        /** The client verifies the certificate. The fixture provides a trusted CA. */
        @Override
        public boolean verifiesTls() { return true; }

        /** Does not show the credentials. */
        @Override
        public String toString() { return "JdkExchange[" + origin + ']'; }
    }

    static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    static JdkExchange connect() throws Exception {
        var host = required("BIGIP_HOST");
        var origin = new URI("https", null, host,
            Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443")), null, null, null);
        var client = HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(10));
        var cert = System.getenv("BIGIP_CA_FILE");
        if (cert != null) {
            var trust = KeyStore.getInstance(KeyStore.getDefaultType());
            trust.load(null, null);
            try (var input = Files.newInputStream(Path.of(cert))) {
                trust.setCertificateEntry("bigip", CertificateFactory.getInstance("X.509").generateCertificate(input));
            }
            var managers = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm());
            managers.init(trust);
            var context = SSLContext.getInstance("TLS");
            context.init(null, managers.getTrustManagers(), null);
            client.sslContext(context);
        }
        var account = required("BIGIP_USERNAME") + ':' + required("BIGIP_PASSWORD");
        return new JdkExchange(client.build(), origin,
            "Basic " + Base64.getEncoder().encodeToString(account.getBytes(java.nio.charset.StandardCharsets.UTF_8)));
    }

    static void write(JdkExchange exchange, SecretResolver resolver, String component, String object,
                      String field, String token) {
        var connection = Connection.exchange(exchange).withAccount(required("BIGIP_USERNAME"));
        var driver = new RestDriver(connection);
        var providers = Providers.journal(Path.of(required("BIGIP_JOURNAL"))).secrets(resolver);
        try (var adaptor = Adaptor.open(Map.of(exchange.origin().getAuthority(), List.of(driver)), providers)) {
            var device = adaptor.device(exchange.origin().getAuthority());
            var key = device.key(component.replace(' ', '/'), object);
            try (var transaction = device.transaction()) {
                transaction.secret(key, List.of(field), SecretToken.named(token));
                transaction.acceptIrreversible();
                var outcome = transaction.commit();
                System.out.printf("%s of %s %s: %s%n", field, component, object,
                    outcome.committed() ? "committed" : "unchanged");
            }
        }
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 3) {
            System.err.println("usage: BigipDriver POOL HTTP_MONITOR SECRET");
            System.exit(2);
        }
        try {
            var exchange = connect();
            var connection = Connection.exchange(exchange).withAccount(required("BIGIP_USERNAME"));
            try (var adaptor = Adaptor.open(Map.of("site", new RestDriver(connection)))) {
                var device = adaptor.device("site");
                var key = device.key(Pool.KIND, args[0]);
                var pool = new Pool(device.load(key).get(key).orElseThrow());
                System.out.printf("%s has %d members%n", args[0], pool.members().size());
            }
            write(exchange, new EnvSecretResolver("SHOP_"), "ltm monitor http", args[1], "password", args[2]);
        } catch (BigipException error) {
            System.err.println(error.code() + ": " + error.getMessage());
            System.exit(1);
        }
    }
}

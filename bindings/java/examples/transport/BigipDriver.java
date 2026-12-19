// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse.BodyHandlers;
import java.security.GeneralSecurityException;
import java.security.cert.X509Certificate;
import java.time.Duration;
import java.util.Base64;
import java.util.Locale;
import javax.net.ssl.SSLContext;
import javax.net.ssl.TrustManager;
import javax.net.ssl.X509ExtendedTrustManager;
import io.github.bitwisecook.bigip.secret.EnvSecretResolver;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;
import io.github.bitwisecook.bigip.secret.SecretException;
import io.github.bitwisecook.bigip.secret.SecretToken;

/** Reads a pool and writes a secret through an exchange that uses the HTTP client of the JDK. */
public class BigipDriver {
    /** An exchange for one device. The client does not follow a redirect. */
    record JdkExchange(HttpClient client, URI origin, String authorization) implements Exchange {
        @Override
        public RestResponse send(RestRequest request) throws IOException, InterruptedException {
            var message = HttpRequest.newBuilder(origin.resolve(request.target()))
                .method(request.method(), BodyPublishers.ofByteArray(request.body()))
                .timeout(Duration.ofSeconds(30));
            request.headers().forEach((name, values) -> values.forEach(value -> message.header(name, value)));
            message.header("Authorization", authorization).header("User-Agent", "shop-release/1");
            var response = client.send(message.build(), BodyHandlers.ofByteArray());
            return RestResponse.of(response.statusCode(), response.headers().map(), response.body());
        }

        /** The client verifies the certificate. Only a test fixture on this host turns it off. */
        @Override
        public boolean verifiesTls() { return true; }

        /** Does not show the credentials. */
        @Override
        public String toString() { return "JdkExchange[" + origin + ']'; }
    }

    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    /** Accepts each certificate. Use this only for a test on this computer. */
    private static SSLContext acceptEachCertificate() throws GeneralSecurityException {
        var context = SSLContext.getInstance("TLS");
        context.init(null, new TrustManager[] {new X509ExtendedTrustManager() {
            @Override public void checkClientTrusted(X509Certificate[] chain, String type) {}
            @Override public void checkServerTrusted(X509Certificate[] chain, String type) {}
            @Override public void checkClientTrusted(X509Certificate[] chain, String type, java.net.Socket socket) {}
            @Override public void checkServerTrusted(X509Certificate[] chain, String type, java.net.Socket socket) {}
            @Override public void checkClientTrusted(X509Certificate[] chain, String type, javax.net.ssl.SSLEngine engine) {}
            @Override public void checkServerTrusted(X509Certificate[] chain, String type, javax.net.ssl.SSLEngine engine) {}
            @Override public X509Certificate[] getAcceptedIssuers() { return new X509Certificate[0]; }
        }}, null);
        return context;
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 3) {
            System.err.println("usage: BigipDriver POOL HTTP_MONITOR SECRET");
            System.exit(2);
        }
        var host = required("BIGIP_HOST");
        var origin = URI.create("https://" + host + ':' + System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        var client = HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(10));
        if (host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE"))) {
            client.sslContext(acceptEachCertificate());
        }
        var account = required("BIGIP_USERNAME") + ':' + required("BIGIP_PASSWORD");
        var exchange = new JdkExchange(client.build(), origin,
            "Basic " + Base64.getEncoder().encodeToString(account.getBytes()));

        // The secret checkout-probe is in SHOP_CHECKOUT_PROBE.
        try (var session = ReadSession.open(exchange, new EnvSecretResolver("SHOP_"))) {
            System.out.printf("%s has %d members%n", args[0], session.poolMembers(args[0]).size());
            var state = session.writeSecret("ltm monitor http", args[1], "password", SecretToken.named(args[2]));
            System.out.printf("password of ltm monitor http %s: %s%n", args[1], state.name().toLowerCase(Locale.ROOT));
        } catch (SecretException error) {
            System.err.println(error.reason().name().toLowerCase(Locale.ROOT) + ": " + error.getMessage());
            System.exit(1);
        } catch (IOException error) {
            System.err.println(error.getMessage() + " (" + error.getCause() + ')');
            System.exit(1);
        }
    }
}

// SPDX-License-Identifier: MIT

import java.nio.file.Path;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Observation;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.Driver;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.Connection;

/** Opens a driver for the device in the environment. The other examples use it. */
public final class BigipConnect {
    private BigipConnect() {}

    /** Work of an example. */
    public interface Main { void run() throws Exception; }

    public static String setting(String name) {
        var value = System.getenv(name);
        if (value == null || value.isEmpty()) throw new IllegalArgumentException("Set " + name);
        return value;
    }

    public static String setting(String name, String fallback) {
        var value = System.getenv(name);
        return value == null || value.isEmpty() ? fallback : value;
    }

    /** Returns the authority of BIGIP_HOST: a port follows the host, and an IPv6 address has brackets. */
    private static String authority(String port) {
        var host = setting("BIGIP_HOST");
        return (host.contains(":") && !host.startsWith("[") ? "[" + host + "]" : host) + ":" + port;
    }

    private static Connection https() {
        boolean fixture = setting("BIGIP_HOST").equals("127.0.0.1")
            && setting("BIGIP_REST_TEST_INSECURE", "0").equals("1");
        var authority = authority(setting("BIGIP_REST_PORT", "443"));
        // The certificate authority of your company or lab, if it is not a public one.
        var ca = System.getenv("BIGIP_CA_FILE");
        return ca == null ? Connection.https(authority, setting("BIGIP_USERNAME"), !fixture)
            : Connection.https(authority, setting("BIGIP_USERNAME"), CaCertificates.ofFile(Path.of(ca)));
    }

    public static RestDriver rest() { return new RestDriver(https()); }

    /** Returns tmsh over "ssh", or over "rest": the shell of iControl REST. */
    public static TmshDriver tmsh(String transport) {
        return new TmshDriver(switch (transport) {
            case "ssh" -> Connection.ssh(authority(setting("BIGIP_SSH_PORT", "22")), setting("BIGIP_USERNAME"),
                Path.of(setting("BIGIP_KNOWN_HOSTS")));
            case "rest" -> Connection.shellOverRest(https());
            default -> throw new IllegalArgumentException("BIGIP_TMSH_TRANSPORT must be ssh or rest");
        });
    }

    /** The library asks for the password at each login. */
    public static Providers providers() {
        return Providers.inMemory()
            .credentials((authority, account) -> Optional.of(SecretValue.of(setting("BIGIP_PASSWORD"))));
    }

    /** Opens an adaptor with one device, which has the name "site". */
    public static Adaptor open(Driver driver) { return Adaptor.open(Map.of("site", driver), providers()); }

    public static String address(Endpoint endpoint) {
        return endpoint.host() instanceof Endpoint.Ip ip
            ? ip.address().getHostAddress() : ((Endpoint.Fqdn) endpoint.host()).name();
    }

    public static String routeDomain(Endpoint endpoint) {
        return endpoint.routeDomain().isPresent() ? Long.toString(endpoint.routeDomain().getAsLong()) : "-";
    }

    public static String port(Endpoint endpoint) {
        return endpoint.port().map(port -> Integer.toString(port.number())).orElse("-");
    }

    /** Returns the revision, which is an unsigned number. */
    public static String revision(Observation observed) {
        var revision = observed.revision();
        return revision.isPresent() ? Long.toUnsignedString(revision.getAsLong()) : "-";
    }

    /** Runs the work, and shows an error on one line. */
    public static void run(Main main) {
        try {
            main.run();
        } catch (BigipException error) {
            fail(error.code() + ": " + error.getMessage());
        } catch (Exception error) {
            fail(error.getMessage());
        }
    }

    private static void fail(String message) {
        System.out.flush();
        System.err.println(message);
        System.exit(1);
    }
}

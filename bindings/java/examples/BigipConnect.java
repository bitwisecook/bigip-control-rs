// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.file.Path;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.Driver;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.model.BigipObject;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.Connection;

/**
 * Opens the device that the environment names. The other examples use this class, thus each of them
 * shows only its own steps. This class does not change the device.
 */
public final class BigipConnect {
    private BigipConnect() {}

    /** Work of an example. */
    public interface Main { void run() throws Exception; }

    /** Returns a variable of the environment, and stops the example if it is not set. */
    public static String setting(String name) {
        var value = System.getenv(name);
        if (value == null || value.isEmpty()) throw new IllegalArgumentException("Set " + name);
        return value;
    }

    /** Returns a variable of the environment, or the fallback if it is not set. */
    public static String setting(String name, String fallback) {
        var value = System.getenv(name);
        return value == null || value.isEmpty() ? fallback : value;
    }

    /** Returns the authority of BIGIP_HOST: a port follows the host, and an IPv6 address has brackets. */
    private static String authority(String port) {
        var host = setting("BIGIP_HOST");
        return (host.contains(":") && !host.startsWith("[") ? "[" + host + "]" : host) + ":" + port;
    }

    /** Makes a connection to iControl REST. It opens at the first read, and not here. */
    private static Connection https() {
        // The tests use a local server without a certificate that a client can verify. Only for that
        // server, and only if the test asks for it, the connection does not verify the certificate.
        boolean fixture = setting("BIGIP_HOST").equals("127.0.0.1")
            && setting("BIGIP_REST_TEST_INSECURE", "0").equals("1");
        var authority = authority(setting("BIGIP_REST_PORT", "443"));
        // The certificate authority of your company or your lab. Set BIGIP_CA_FILE if it is not a public one.
        var ca = System.getenv("BIGIP_CA_FILE");
        return ca == null ? Connection.https(authority, setting("BIGIP_USERNAME"), !fixture)
            : Connection.https(authority, setting("BIGIP_USERNAME"), CaCertificates.ofFile(Path.of(ca)));
    }

    /** Returns a driver for iControl REST. */
    public static RestDriver rest() { return new RestDriver(https()); }

    /**
     * Returns a driver for tmsh. The transport is "ssh", or "rest" for the shell of iControl REST. The
     * library connects by SSH only to a device whose host key is in the known-hosts file.
     */
    public static TmshDriver tmsh(String transport) {
        return new TmshDriver(switch (transport) {
            case "ssh" -> Connection.ssh(authority(setting("BIGIP_SSH_PORT", "22")), setting("BIGIP_USERNAME"),
                Path.of(setting("BIGIP_KNOWN_HOSTS")));
            case "rest" -> Connection.shellOverRest(https());
            default -> throw new IllegalArgumentException("BIGIP_TMSH_TRANSPORT must be ssh or rest");
        });
    }

    /**
     * Returns the password from the environment. The library asks for it at each login, and does not keep
     * it. A larger program can read it from a vault.
     */
    public static Providers providers() {
        return Providers.inMemory()
            .credentials((authority, account) -> Optional.of(SecretValue.of(setting("BIGIP_PASSWORD"))));
    }

    /** Opens an adaptor with one device, which has the name "site". */
    public static Adaptor open(Driver driver) { return Adaptor.open(Map.of("site", driver), providers()); }

    /** Returns the IP address of an endpoint, or its DNS name. */
    public static String address(Endpoint endpoint) {
        return endpoint.host() instanceof Endpoint.Ip ip
            ? ip.address().getHostAddress() : ((Endpoint.Fqdn) endpoint.host()).name();
    }

    /** Returns the route domain, or "-" if the endpoint uses that of its partition. */
    public static String routeDomain(Endpoint endpoint) {
        return endpoint.routeDomain().isPresent() ? Long.toString(endpoint.routeDomain().getAsLong()) : "-";
    }

    /** Returns the port, or "-" if the endpoint has none. */
    public static String port(Endpoint endpoint) {
        return endpoint.port().map(port -> Integer.toString(port.number())).orElse("-");
    }

    /**
     * Returns the revision of an object. The device increases it with each change. It is an unsigned
     * number, and tmsh does not always give it.
     */
    public static String revision(BigipObject object) {
        var revision = object.observation().revision();
        return revision.isPresent() ? Long.toUnsignedString(revision.getAsLong()) : "-";
    }

    /**
     * Runs the work, and shows an error on one line. The code of an error does not change between
     * versions, thus a script can use it.
     */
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

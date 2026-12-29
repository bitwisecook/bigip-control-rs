// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.file.Path;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.NotFoundException;
import io.github.bitwisecook.bigip.model.ltm.ProfileClientSsl;
import io.github.bitwisecook.bigip.model.ltm.Virtual;
import io.github.bitwisecook.bigip.transport.Connection;

/**
 * Shows the certificate and the key of each client SSL profile of a virtual server. The program reads
 * a UCS archive. It does not connect to a device, and it changes nothing.
 */
public class BigipCertificatePath {
    public static void main(String[] args) {
        if (args.length != 2) {
            System.err.println("usage: BigipCertificatePath ARCHIVE VIRTUAL_SERVER");
            System.exit(2);
        }

        // Open the archive as a device. A live device uses the same steps after this one.
        var driver = new ArchiveDriver(Connection.file(Path.of(args[0]))).withFormat(ArchiveFormat.UCS);
        try (var adaptor = Adaptor.open(Map.of("backup", driver))) {
            // Load the virtual servers and all the objects on the two paths.
            // This is the only step that reads. The steps after it use the view.
            var view = adaptor.device("backup").load(LoadOptions.of(Virtual.class)
                .follow("profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"));
            show(view.get(Virtual.class, args[1]));
        } catch (NotFoundException missing) {
            System.err.println(missing.text());
            System.exit(1);
        }
    }

    static void show(Virtual server) {
        // A virtual server can have many profiles, for example TCP and HTTP.
        // Use only the client SSL profiles, because they hold the certificates for clients.
        for (var profile : server.profiles().ofType(ProfileClientSsl.class)) {
            // A profile can have more than one pair, for example one for RSA and one for ECDSA.
            for (var entry : profile.certKeyChain().values()) {
                // Follow the links to the certificate and to the key.
                // An empty value shows that the profile does not have one.
                var certificate = entry.cert().orElse(null);
                var key = entry.key().orElse(null);
                if (certificate == null || key == null) continue;

                // Show the serial number. The library reads it from the certificate file.
                System.out.println("certificate " + certificate.name() + " " + certificate.serialNumber().orElse("-"));

                // Compare the public key of the certificate with the public key of the key.
                // A key with a passphrase gives an exception, because the archive does not show its public key.
                try {
                    System.out.println(certificate.matches(key) ? "the pair matches" : "the pair does not match");
                } catch (BigipException error) {
                    System.out.println("no answer: " + error.code());
                }
            }
        }
    }
}

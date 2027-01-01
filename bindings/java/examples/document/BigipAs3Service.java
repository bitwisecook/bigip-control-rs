// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the pool and the certificates of each HTTPS service in an AS3 declaration.
//
// The program reads a file. It does not connect to a device, and it changes nothing.
//
//   java BigipAs3Service declaration.json

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import io.github.bitwisecook.bigip.document.Reference;
import io.github.bitwisecook.bigip.document.as3.As3Documents;
import io.github.bitwisecook.bigip.document.as3.ServiceHttps;
import io.github.bitwisecook.bigip.document.as3.TlsServer;

public class BigipAs3Service {
    public static void main(String[] args) throws IOException {
        if (args.length != 1) {
            System.err.println("usage: BigipAs3Service declaration.json");
            System.exit(2);
        }

        // Read the declaration. The library finds each block, each default and each link.
        var declaration = As3Documents.parse(Files.readString(Path.of(args[0])));

        // Show what does not follow the types of AS3. The program continues, because a warning can
        // be correct for another version of AS3.
        declaration.findings().forEach(System.out::println);

        // Take each HTTPS service, in each application of each tenant.
        for (var service : declaration.all(ServiceHttps.class)) {
            // The declaration does not have to give the port. Its default is then 443.
            System.out.println(service.node() + ", port " + service.virtualPort());

            // Follow the link to the pool. It can lead to a pool in the declaration, or to a pool
            // that is already on the device. This program shows only the first.
            if (service.pool().orElse(null) instanceof Reference.To<?>(var pool)) {
                System.out.println("  pool " + pool.node());
            }

            // The service can use a client SSL profile that is already on the device. The
            // declaration then has no certificate to show.
            if (!(service.serverTLS().orElse(null) instanceof TlsServer tls)) continue;

            // Each entry has a link to a certificate. The certificate has its key beside it. Do not
            // print the key. Only tell if the declaration gives one.
            for (var entry : tls.certificates()) {
                if (!(entry.certificate() instanceof Reference.To<?>)) continue;
                var certificate = entry.certificate().block();
                var key = certificate.privateKey().isPresent() ? "with" : "without";
                System.out.println("  certificate " + certificate.node() + ", " + key + " its key");
            }
        }
    }
}

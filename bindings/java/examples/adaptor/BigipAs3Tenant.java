// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.file.Files;
import java.nio.file.Path;

/**
 * Shows what AS3 changes for one tenant, and deploys the tenant. The program needs a BIG-IP with AS3, and
 * the account of an administrator. Without --apply, it changes no object of the tenant. With --apply, it
 * changes the device. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
 */
public class BigipAs3Tenant {
    public static void main(String[] args) {
        BigipConnect.run(() -> {
            boolean apply = args.length == 3 && args[2].equals("--apply");
            if (args.length != 2 && !apply) {
                throw new IllegalArgumentException("usage: BigipAs3Tenant DECLARATION TENANT [--apply]");
            }
            // Read the declaration from the file. A secret must be a token, for example
            // {"secret": "probe", "version": "1"}.
            var declaration = Files.readString(Path.of(args[0]));

            // Make a transaction for one tenant. AS3 owns the full partition of the tenant. The owner is the
            // name of your application. No other owner can change the partition after this. The library makes
            // the request ID.
            try (var adaptor = BigipConnect.open(BigipConnect.rest());
                 var change = adaptor.device("site").as3Workload(declaration, args[1], "example-shop", null)) {
                // Compare the declaration with the device. AS3 changes no object of the tenant. AS3 keeps a
                // record of the comparison, so the account must have permission to change the device.
                change.compare();

                // Show each object that AS3 makes, changes or deletes. AS3 deletes an object that is in the
                // partition and not in the declaration.
                for (var review : change.tenantReviews()) {
                    System.out.println("AS3 " + review.version());
                    for (var item : review.changes()) {
                        // AS3 encrypts each secret again, so no comparison shows if a secret is another one.
                        var effect = item.onlySecrets() ? "can't compare the secret of" : item.effectText();
                        System.out.println(effect + ' ' + item.key().kind() + ' ' + item.key().name());
                    }
                }

                // Show the reasons that stop the change, and the steps without an undo. A device that the
                // laboratory did not test gives the code bigip.qualify.capability.
                var preview = change.preview();
                preview.blockers().forEach(problem ->
                    System.out.println("stopped: " + problem.code() + ": " + problem.getMessage()));
                preview.irreversible().forEach(problem -> System.out.println("no undo: " + problem.getMessage()));

                // Deploy the tenant. The library compares the stored declaration again before the request. A
                // change of a different program after the preview gives an error, and the device stays the same.
                if (apply) System.out.println("committed: " + change.commit().committed());
            }
        });
    }
}

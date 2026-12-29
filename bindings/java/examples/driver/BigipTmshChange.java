// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.util.List;
import io.github.bitwisecook.bigip.driver.Tmsh;
import io.github.bitwisecook.bigip.driver.Tmsh.Command;
import io.github.bitwisecook.bigip.driver.Tmsh.Mode;
import io.github.bitwisecook.bigip.driver.Tmsh.Query;
import io.github.bitwisecook.bigip.driver.Tmsh.Verb;
import io.github.bitwisecook.bigip.errors.BigipException;

/**
 * Reads the description of a pool with tmsh, and changes it. This program changes the device. It uses
 * the driver directly, thus there is no preview and no record of the change for a revert.
 */
public class BigipTmshChange {
    /** Shows the description in the output of tmsh. The library reads the output into entries. */
    private static void print(String pool, Tmsh.Output output) {
        for (var entry : output.entries().orElseThrow()) {
            for (var setting : entry.settings()) {
                if (setting.name().equals("description")) System.out.println(pool + " has description " + setting.value());
            }
        }
    }

    private static void change(String pool, String description) {
        var driver = BigipConnect.tmsh(BigipConnect.setting("BIGIP_TMSH_TRANSPORT", "ssh"));
        var providers = BigipConnect.providers();
        // Make the two commands. The library quotes each argument, thus a description can have spaces.
        var query = Query.list("ltm pool").named(pool);
        var change = Command.of(Verb.MODIFY, "ltm pool").named(pool).arguments("description", description);
        // Show the description before the change.
        print(pool, driver.read(query, providers));

        // Send the command in a transaction that the device only validates. The device finds the errors,
        // and changes nothing. An error stops the program here.
        var writer = driver.writer(providers);
        writer.transaction(List.of(change), Mode.VALIDATE);

        // Change the description, and read it again from the device.
        writer.run(change);
        print(pool, driver.read(query, providers));
    }

    public static void main(String[] args) {
        if (args.length != 2) {
            System.err.println("usage: BigipTmshChange POOL DESCRIPTION");
            System.exit(2);
        }
        try {
            change(args[0], args[1]);
        } catch (BigipException error) {
            // The delivery tells how far the change came. After "not-sent", the device has no change. After
            // "maybe-delivered", read the pool again before you send the change again.
            System.err.println(error.delivery() + ": " + error.getMessage());
            System.exit(1);
        }
    }
}

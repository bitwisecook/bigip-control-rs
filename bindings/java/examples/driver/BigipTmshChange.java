// SPDX-License-Identifier: MIT

import java.util.List;
import io.github.bitwisecook.bigip.driver.Tmsh;
import io.github.bitwisecook.bigip.driver.Tmsh.Command;
import io.github.bitwisecook.bigip.driver.Tmsh.Mode;
import io.github.bitwisecook.bigip.driver.Tmsh.Query;
import io.github.bitwisecook.bigip.driver.Tmsh.Verb;
import io.github.bitwisecook.bigip.errors.BigipException;

/** Reads the description of a pool through tmsh, and changes it. */
public class BigipTmshChange {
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
        var query = Query.list("ltm pool").named(pool);
        var change = Command.of(Verb.MODIFY, "ltm pool").named(pool).arguments("description", description);
        print(pool, driver.read(query, providers));
        var writer = driver.writer(providers);
        writer.transaction(List.of(change), Mode.VALIDATE); // the device finds the errors, and changes nothing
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
            // The delivery tells how far the change came.
            System.err.println(error.delivery() + ": " + error.getMessage());
            System.exit(1);
        }
    }
}

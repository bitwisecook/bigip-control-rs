// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Locale;
import org.tcllsp.bigip.Application.ObjectIdentity;
import org.tcllsp.bigip.Estate;

public class BigipEstate {
    private static String object(ObjectIdentity identity) {
        return identity.authority() + " " + identity.name();
    }

    public static void main(String[] args) {
        if (args.length != 1) {
            System.err.println("usage: BigipEstate CHECKOUT_FIXTURE.json");
            System.exit(2);
        }
        try {
            var fixture = Files.readAllBytes(Path.of(args[0]));
            var check = Estate.preflight(fixture);
            System.out.printf("blockers %d%n", check.blockers().size());
            for (var blocker : check.blockers()) {
                System.out.printf("blocker %s%s%n", blocker.object().map(id -> object(id) + " ").orElse(""),
                    blocker.reason());
            }
            if (!check.ready()) return;

            var result = Estate.rehearse(fixture);
            System.out.printf("mode %s%n", result.mode().name().toLowerCase(Locale.ROOT));
            result.failure().ifPresent(reason -> System.out.println("failure " + reason));
            for (var write : result.writes()) {
                System.out.printf("%s %s %s%n", write.restoring() ? "restore" : "apply", object(write.object()),
                    write.applied() ? "accepted" : "rejected");
            }
            for (var pending : result.pending()) System.out.println("pending " + object(pending));
            for (var observation : result.observations()) {
                System.out.printf("observed %s %s%s%n", observation.state().name().toLowerCase(Locale.ROOT),
                    object(observation.object()),
                    observation.configurationJson().map(value -> " configuration " + value).orElse(""));
            }
        } catch (IOException | IllegalArgumentException error) {
            System.err.println(error.getMessage());
            System.exit(1);
        }
    }
}

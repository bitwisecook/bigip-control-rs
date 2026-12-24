// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Locale;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.model.ObjectIdentity;

/**
 * Rehearses a change of more than one device in memory. The program reads the devices and the change
 * from a JSON file. It does not connect to a device.
 */
public class BigipEstate {
    private static String object(ObjectIdentity identity) {
        return identity.authority() + " " + identity.name();
    }

    private static void preview(byte[] fixture) {
        // Show the steps in their order. A step that activates moves traffic, and a step that prepares
        // does not. A step waits for each of its prerequisites.
        for (var step : Estate.preview(fixture)) {
            System.out.printf("preview %s %s %s", step.action().name().toLowerCase(Locale.ROOT),
                step.activation() ? "activate" : "prepare", object(step.object()));
            for (var dependency : step.prerequisites()) System.out.print(" requires " + object(dependency));
            step.reason().ifPresent(reason -> System.out.print(" reason " + reason));
            System.out.println();
        }
    }

    public static void main(String[] args) {
        boolean previewOnly = args.length == 2 && args[0].equals("--preview");
        if (args.length != 1 && !previewOnly) {
            System.err.println("usage: BigipEstate [--preview] CHECKOUT_FIXTURE.json");
            System.exit(2);
        }
        try {
            var fixture = Files.readAllBytes(Path.of(args[args.length - 1]));
            if (previewOnly) {
                preview(fixture);
                return;
            }
            // Make sure that nothing prevents the change. A blocker tells the object and the reason.
            // The rehearsal does not start if there is one.
            var check = Estate.preflight(fixture);
            System.out.printf("blockers %d%n", check.blockers().size());
            for (var blocker : check.blockers()) {
                System.out.printf("blocker %s%s%n", blocker.object().map(id -> object(id) + " ").orElse(""),
                    blocker.reason());
            }
            if (!check.ready()) return;

            // Apply the steps to the devices in memory. If one step fails, the rehearsal restores the objects.
            var result = Estate.rehearse(fixture);
            System.out.printf("mode %s%n", result.mode().name().toLowerCase(Locale.ROOT));
            result.failure().ifPresent(reason -> System.out.println("failure " + reason));
            // Show each write in its order, also those that restore an object.
            for (var write : result.writes()) {
                System.out.printf("%s %s %s%n", write.restoring() ? "restore" : "apply", object(write.object()),
                    write.applied() ? "accepted" : "rejected");
            }
            // Show the objects that still need a write, and then the state of each object at the end.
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.util.List;
import java.util.Optional;
import io.github.bitwisecook.bigip.driver.Declared;
import io.github.bitwisecook.bigip.driver.RestDriver;

/**
 * Compares two declarations of an application, and shows if the device accepts the change. The program
 * reads from a device with the Declarative API of BIG-IP 21.1. It does not change the device.
 */
public class BigipDeclared {
    /** Declares an application with one pool. The properties of the pool are JSON, as in the API. */
    private static Optional<Declared.Declaration> shop(String application, String description) {
        var pool = new Declared.Resource("tm:ltm:pool", """
            {"name": "web", "description": "%s", "members": [{"name": "192.0.2.10:80"}]}""".formatted(description));
        return Optional.of(new Declared.Declaration(application, List.of(pool)));
    }

    private static void show(RestDriver driver, String application) {
        var providers = BigipConnect.providers();
        // Compare the two declarations. The plan has each property that changes. This step does not connect.
        var plan = Declared.plan(shop(application, "before"), shop(application, "after"));
        // Read which device answers, and which applications it has.
        var list = driver.declaredApplications(providers);
        System.out.printf("%s %s %s%n", list.device().member(), list.device().version(), list.device().build());
        list.applications().forEach(System.out::println);
        // Read the application of the argument. The device does not have to have it.
        // Show the kind and the path of each of its objects.
        driver.declaredApplication(application, providers).application().ifPresent(observed ->
            observed.resources().forEach(resource ->
                System.out.printf("%s %s%n", resource.kind(), resource.path())));
        // Show each object that the plan changes, with the names of the properties.
        for (var change : plan.changes()) {
            System.out.printf("%s %s %s%n", change.resource().kind(), change.resource().name(),
                String.join(" ", change.properties()));
        }
        // Make sure that the device can accept the plan. A blocker tells why it cannot.
        // This step only reads.
        var check = driver.checkDeclared(plan, providers);
        System.out.println("ready " + check.ready());
        check.blockers().forEach(blocker -> System.out.println(blocker.message()));
        // Show each property that the reply of the device does not confirm.
        check.comparison().ifPresent(comparison -> comparison.unconfirmed().forEach(row ->
            System.out.printf("%s %s %s%n", row.resource().kind(), row.resource().name(), row.property())));
    }

    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length != 1) throw new IllegalArgumentException("usage: BigipDeclared APPLICATION");
            show(BigipConnect.rest(), args[0]);
        });
    }
}

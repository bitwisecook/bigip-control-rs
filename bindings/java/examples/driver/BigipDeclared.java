// SPDX-License-Identifier: MIT

import java.util.List;
import java.util.Optional;
import io.github.bitwisecook.bigip.driver.Declared;
import io.github.bitwisecook.bigip.driver.RestDriver;

public class BigipDeclared {
    private static Optional<Declared.Declaration> shop(String application, String description) {
        var pool = new Declared.Resource("tm:ltm:pool", """
            {"name": "web", "description": "%s", "members": [{"name": "192.0.2.10:80"}]}""".formatted(description));
        return Optional.of(new Declared.Declaration(application, List.of(pool)));
    }

    private static void show(RestDriver driver, String application) {
        var providers = BigipConnect.providers();
        var plan = Declared.plan(shop(application, "before"), shop(application, "after"));
        var list = driver.declaredApplications(providers);
        System.out.printf("%s %s %s%n", list.device().member(), list.device().version(), list.device().build());
        list.applications().forEach(System.out::println);
        driver.declaredApplication(application, providers).application().ifPresent(observed ->
            observed.resources().forEach(resource ->
                System.out.printf("%s %s%n", resource.kind(), resource.path())));
        for (var change : plan.changes()) {
            System.out.printf("%s %s %s%n", change.resource().kind(), change.resource().name(),
                String.join(" ", change.properties()));
        }
        var check = driver.checkDeclared(plan, providers);
        System.out.println("ready " + check.ready());
        check.blockers().forEach(blocker -> System.out.println(blocker.message()));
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

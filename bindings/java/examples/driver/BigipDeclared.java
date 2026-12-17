// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.util.List;
import java.util.Locale;
import java.util.Optional;
import io.github.bitwisecook.bigip.driver.Declared;
import io.github.bitwisecook.bigip.adaptor.ReadSession;

public class BigipDeclared {
    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    private static Optional<Declared.Declaration> shop(String application, String description) {
        var pool = new Declared.Resource("tm:ltm:pool", """
            {"name": "web", "description": "%s", "members": [{"name": "192.0.2.10:80"}]}""".formatted(description));
        return Optional.of(new Declared.Declaration(application, List.of(pool)));
    }

    public static void main(String[] args) throws IOException {
        if (args.length < 1) throw new IllegalArgumentException("usage: BigipDeclared APPLICATION [--apply]");
        var application = args[0];
        var host = required("BIGIP_HOST");
        var username = required("BIGIP_USERNAME");
        var password = required("BIGIP_PASSWORD");
        var port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean verify = !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));
        var plan = Declared.plan(shop(application, "before"), shop(application, "after"));
        try {
            if (args.length > 1 && args[1].equals("--apply")) {
                var applied = Declared.apply(host, username, password, port, verify, plan, true);
                System.out.printf("%s %s%n", applied.application(), applied.action());
                return;
            }
            try (var session = ReadSession.openRest(host, username, password, port, verify)) {
                show(session, application, plan);
            }
        } catch (Declared.RequestException error) {
            System.err.println(error.failure().name().toLowerCase(Locale.ROOT) + ": " + error.getMessage());
            System.exit(1);
        }
    }

    private static void show(ReadSession session, String application, Declared.Plan plan) throws IOException {
        var list = session.declaredApplications();
        System.out.printf("%s %s %s%n", list.device().member(), list.device().version(), list.device().build());
        list.applications().forEach(System.out::println);
        session.declaredApplication(application).application().ifPresent(observed ->
            observed.resources().forEach(resource ->
                System.out.printf("%s %s%n", resource.kind(), resource.path())));
        for (var change : plan.changes()) {
            System.out.printf("%s %s %s%n", change.resource().kind(), change.resource().name(),
                String.join(" ", change.properties()));
        }
        var check = session.checkDeclared(plan);
        System.out.println("ready " + check.ready());
        check.blockers().forEach(blocker -> System.out.println(blocker.message()));
        check.comparison().ifPresent(comparison -> comparison.unconfirmed().forEach(row ->
            System.out.printf("%s %s %s%n", row.resource().kind(), row.resource().name(), row.property())));
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.time.Duration;
import java.util.List;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.RestResponse;
import io.github.bitwisecook.bigip.secret.SecretException;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.driver.Tmsh;
import io.github.bitwisecook.bigip.driver.Tmsh.Argument;
import io.github.bitwisecook.bigip.driver.Tmsh.Command;
import io.github.bitwisecook.bigip.driver.Tmsh.Delivery;
import io.github.bitwisecook.bigip.driver.Tmsh.Mode;
import io.github.bitwisecook.bigip.driver.Tmsh.Query;
import io.github.bitwisecook.bigip.driver.Tmsh.Verb;
import io.github.bitwisecook.bigip.driver.TmshWriter;

/** Sends the requests of bindings/tests/test_tmsh_change.py, in their order. */
public class TmshChangeTest {
    private interface Call { void run() throws IOException; }

    private static <T extends Exception> T fails(Class<T> type, Call call) {
        try {
            call.run();
        } catch (Exception error) {
            if (!type.isInstance(error)) throw new AssertionError("expected " + type, error);
            assert !String.valueOf(error.getMessage()).contains("hunter2") : "the message has the secret";
            return type.cast(error);
        }
        throw new AssertionError("expected " + type);
    }

    private static void refused(Delivery delivery, String message, Call call) {
        var error = fails(Tmsh.ChangeException.class, call);
        assert error.delivery() == delivery && error.getMessage().contains(message) : error;
    }

    private static void check(Tmsh.Output output) {
        assert output.warnings().equals(List.of("ltm/pool is deprecated")) : output;
        assert output.options().equals(List.of("all-properties")) : output;
        var entry = output.entries().orElseThrow().get(0);
        assert entry.header().equals("ltm pool web") && entry.name().equals(Optional.of("/Common/web")) : entry;
        assert entry.settings().equals(List.of(new Tmsh.Setting("load-balancing-mode", "round-robin"),
            new Tmsh.Setting("members", "none"))) : entry;
        assert output.text().startsWith("ltm pool web {") && entry.body().contains("members none") : output;
    }

    private static void checkReads(ReadSession session, TmshWriter writer) throws IOException {
        var pool = Query.list("ltm pool").named("/Common/web");
        check(session.tmsh(pool));
        session.tmsh(Query.show("ltm pool").matching("/Common/w*").arguments("members"));
        session.tmsh(Query.list("ltm pool").inFolder("/Common").withoutDefaults());
        var help = session.tmsh(Query.help("ltm pool"));
        assert help.entries().isEmpty() && help.text().equals("done") : help;
        assert fails(IOException.class, () -> session.tmsh(Query.list("sys nothing").named("a")))
            .getMessage().contains("01020036:3");
        fails(IOException.class, () -> session.tmsh(Query.list("ltm pool").named("all")));
        fails(IOException.class, () -> session.tmsh(Query.list("ltm pool; reboot")));
        check(writer.read(pool));
    }

    private static void checkChanges(TmshWriter writer) throws IOException {
        for (var verb : Verb.values()) assert writer.run(Command.of(verb, "ltm pool").named("a")).equals("done");
        writer.run(Command.reboot());
        writer.run(Command.shutdown());
        writer.run(Command.toFile(Query.show("sys connection"), "connections"));
        writer.run(Command.of(Verb.DELETE, "ltm pool").matching("/Common/w*"));
        var members = Command.of(Verb.MODIFY, "ltm pool").named("/Common/web").arguments("members", "add")
            .argument(Argument.block(Argument.of("192.0.2.1:80"), Argument.block("description", "two words")));
        writer.run(members);
        writer.transaction(List.of(members), Mode.VALIDATE);
        writer.transaction(List.of(members), Mode.APPLY);
        var stanza = "ltm data-group internal /Common/a {\n    type string\n}\n";
        writer.merge(stanza, Mode.APPLY);
        writer.merge(stanza, Mode.VALIDATE);
        assert !writer.edit("ltm pool", "/Common/web", Mode.APPLY, text -> text);
        assert writer.edit("ltm pool", "/Common/web", Mode.APPLY, text -> text + "# edited\n");
    }

    private static void checkFailures(TmshWriter writer) {
        refused(Delivery.ANSWERED, "01020036:3", () -> writer.run(Command.of(Verb.SAVE, "sys config")));
        refused(Delivery.MAYBE_DELIVERED, "not known", () -> writer.run(Command.of(Verb.RUN, "util ping")));
        refused(Delivery.NOT_SENT, "more than one object", () -> writer.run(Command.of(Verb.DELETE, "ltm pool").named("all")));
        refused(Delivery.NOT_SENT, "no commands", () -> writer.transaction(List.of(), Mode.APPLY));
        refused(Delivery.NOT_SENT, "only create, modify and delete",
            () -> writer.transaction(List.of(Command.reboot()), Mode.APPLY));
        var password = Command.of(Verb.MODIFY, "ltm monitor http").named("p").arguments("password")
            .argument(Argument.secret(SecretToken.named("probe")));
        assert fails(SecretException.class, () -> writer.run(password)).reason() == SecretException.Reason.NO_RESOLVER;
        writer.withSecrets(lookup -> Optional.of(SecretValue.of("sentinel-hunter2")));
        refused(Delivery.NOT_SENT, "Use SSH", () -> writer.run(password));
    }

    /** A device in memory that answers to each command, or throws an exception. */
    private static void checkDriver() throws IOException {
        var failedMethod = new String[1];
        Exchange driver = request -> {
            var body = switch (request.target()) {
                case "/mgmt/tm/sys/version" -> "{\"entries\":{\"version\":{\"nestedStats\":{\"entries\":{"
                    + "\"Version\":{\"description\":\"21.1.0.4\"},\"Build\":{\"description\":\"0.0.3\"}}}}}}";
                case "/mgmt/tm/cm/device" -> "{\"items\":[{\"selfDevice\":true,\"machineId\":\"lab\"}]}";
                default -> "{\"kind\":\"tm:util:bash:runstate\",\"command\":\"run\",\"commandResult\":\"done"
                    + "\\n__bigip_shell_status=0\\n\"}";
            };
            if (request.method().equals(failedMethod[0])) throw new IllegalStateException("offline");
            return RestResponse.of(200, java.util.Map.of(), body.getBytes());
        };
        var writer = TmshWriter.open(driver);
        try (var session = ReadSession.open(driver)) {
            System.gc(); // the writer keeps the driver
            assert writer.run(Command.of(Verb.SAVE, "sys config")).equals("done");
            assert session.tmsh(Query.help("ltm")).text().equals("done");
            failedMethod[0] = "GET";
            var checked = fails(Tmsh.ChangeException.class, () -> writer.run(Command.reboot()));
            assert checked.delivery() == Delivery.NOT_SENT && checked.getCause() instanceof IllegalStateException : checked;
            failedMethod[0] = "POST";
            var sent = fails(Tmsh.ChangeException.class, () -> writer.run(Command.reboot()));
            assert sent.delivery() == Delivery.MAYBE_DELIVERED && sent.getCause() instanceof IllegalStateException : sent;
        }
        writer.close();
        fails(IllegalStateException.class, () -> writer.run(Command.reboot()));
    }

    public static void main(String[] args) throws IOException {
        checkDriver();
        int port = Integer.parseInt(System.getenv("BIGIP_REST_PORT"));
        try (var session = ReadSession.openTmshOverRest("127.0.0.1", "reader", "fixture", port, false);
             var writer = TmshWriter.openRest("127.0.0.1", "reader", "fixture", port, false)
                 .within(Duration.ofSeconds(90))) {
            checkReads(session, writer);
            checkChanges(writer);
            checkFailures(writer);
        }
    }
}

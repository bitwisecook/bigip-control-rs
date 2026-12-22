// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.time.Duration;
import java.util.List;
import java.util.Optional;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CountDownLatch;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.Tmsh;
import io.github.bitwisecook.bigip.driver.Tmsh.Argument;
import io.github.bitwisecook.bigip.driver.Tmsh.Command;
import io.github.bitwisecook.bigip.driver.Tmsh.Mode;
import io.github.bitwisecook.bigip.driver.Tmsh.Query;
import io.github.bitwisecook.bigip.driver.Tmsh.Verb;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.driver.TmshWriter;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.RestResponse;

/** Sends the requests of bindings/tests/test_tmsh_change.py, in their order. */
public class TmshChangeTest {
    private static BigipException refused(String delivery, String message, Runnable call) {
        try {
            call.run();
        } catch (BigipException error) {
            assert error.delivery().equals(delivery) && error.getMessage().contains(message) : error.record();
            assert !error.record().contains("hunter2") : "the record has the secret";
            return error;
        }
        throw new AssertionError("expected a failure with " + message);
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

    private static void checkReads(TmshDriver driver, Providers providers) {
        var pool = Query.list("ltm pool").named("/Common/web");
        check(driver.read(pool, providers));
        driver.read(Query.show("ltm pool").matching("/Common/w*").arguments("members"), providers);
        driver.read(Query.list("ltm pool").inFolder("/Common").withoutDefaults(), providers);
        var help = driver.read(Query.help("ltm pool"), providers);
        assert help.entries().isEmpty() && help.text().equals("done") : help;
        refused("answered", "01020036:3", () -> driver.read(Query.list("sys nothing").named("a"), providers));
        refused("not-sent", "", () -> driver.read(Query.list("ltm pool").named("all"), providers));
        refused("not-sent", "", () -> driver.read(Query.list("ltm pool; reboot"), providers));
        check(driver.read(pool, providers));
    }

    private static void checkChanges(TmshWriter writer) {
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

    private static void checkFailures(TmshDriver driver, Providers providers) {
        var writer = driver.writer(providers);
        refused("answered", "01020036:3", () -> writer.run(Command.of(Verb.SAVE, "sys config")));
        refused("maybe-delivered", "", () -> writer.run(Command.of(Verb.RUN, "util ping")));
        refused("not-sent", "more than one object", () -> writer.run(Command.of(Verb.DELETE, "ltm pool").named("all")));
        refused("not-sent", "no commands", () -> writer.transaction(List.of(), Mode.APPLY));
        refused("not-sent", "only create, modify and delete",
            () -> writer.transaction(List.of(Command.reboot()), Mode.APPLY));
        var password = Command.of(Verb.MODIFY, "ltm monitor http").named("p").arguments("password")
            .argument(Argument.secret(SecretToken.named("probe")));
        refused("not-sent", "", () -> writer.run(password));
        var resolver = providers.secrets(lookup -> Optional.of(SecretValue.of("sentinel-hunter2")));
        refused("not-sent", "SSH", () -> driver.writer(resolver).run(password));
    }

    /** A device in memory that answers to each command, or throws an exception. */
    private static void checkExchange() throws InterruptedException {
        var failedMethod = new String[1];
        var arrived = new CountDownLatch(1);
        Exchange exchange = request -> {
            var body = switch (request.target()) {
                case "/mgmt/tm/sys/version" -> "{\"entries\":{\"version\":{\"nestedStats\":{\"entries\":{"
                    + "\"Version\":{\"description\":\"21.1.0.4\"},\"Build\":{\"description\":\"0.0.3\"}}}}}}";
                case "/mgmt/tm/cm/device" -> "{\"items\":[{\"selfDevice\":true,\"machineId\":\"lab\"}]}";
                default -> "{\"kind\":\"tm:util:bash:runstate\",\"command\":\"run\",\"commandResult\":\"done"
                    + "\\n__bigip_shell_status=0\\n\"}";
            };
            if ("block".equals(failedMethod[0])) {
                arrived.countDown();
                Thread.sleep(Duration.ofSeconds(5));
            }
            if (request.method().equals(failedMethod[0])) throw new IllegalStateException("offline");
            return RestResponse.of(200, java.util.Map.of(), body.getBytes());
        };
        var driver = new TmshDriver(Connection.shellOverRest(Connection.exchange(exchange)));
        var writer = driver.writer();
        System.gc(); // the driver keeps the exchange
        assert writer.run(Command.of(Verb.SAVE, "sys config")).equals("done");
        assert driver.read(Query.help("ltm")).text().equals("done");
        failedMethod[0] = "POST";
        var sent = refused("maybe-delivered", "", () -> writer.run(Command.reboot()));
        assert sent.getCause() instanceof IllegalStateException : sent;

        // An interrupt ends the wait of a request that the device does not answer.
        failedMethod[0] = "block";
        var stopped = new Throwable[1];
        var thread = Thread.ofVirtual().start(() -> {
            try {
                driver.read(Query.help("ltm"));
            } catch (CancellationException cancelled) {
                stopped[0] = Thread.currentThread().isInterrupted() ? cancelled : null;
            }
        });
        arrived.await();
        long start = System.nanoTime();
        thread.interrupt();
        thread.join();
        assert stopped[0] != null && System.nanoTime() - start < 4_000_000_000L;
    }

    public static void main(String[] args) throws InterruptedException {
        checkExchange();
        var https = Connection.https("127.0.0.1:" + System.getenv("BIGIP_REST_PORT"), "reader", false);
        var driver = new TmshDriver(Connection.shellOverRest(https));
        var providers = Providers.inMemory().credentials((authority, account) -> Optional.of(SecretValue.of("fixture")));
        checkReads(driver, providers);
        checkChanges(driver.writer(providers).within(Duration.ofSeconds(90)));
        checkFailures(driver, providers);
    }
}

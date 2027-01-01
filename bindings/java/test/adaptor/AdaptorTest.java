// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The adaptor in Java: an adaptor, a device, a load, and a transaction with its run and
// outcome, and a prepared transaction, over the fixture device. Run it with -ea and -Xcheck:jni.

import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.time.Instant;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;
import io.github.bitwisecook.bigip.Json;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Adoption;
import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor;
import io.github.bitwisecook.bigip.adaptor.AsyncOutcome;
import io.github.bitwisecook.bigip.adaptor.AsyncRun;
import io.github.bitwisecook.bigip.adaptor.Change;
import io.github.bitwisecook.bigip.adaptor.Desired;
import io.github.bitwisecook.bigip.adaptor.Device;
import io.github.bitwisecook.bigip.adaptor.FieldState;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.Prepared;
import io.github.bitwisecook.bigip.adaptor.PersistenceQuery;
import io.github.bitwisecook.bigip.adaptor.Presence;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.adaptor.Run;
import io.github.bitwisecook.bigip.adaptor.Transaction;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.driver.Driver;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.driver.TmctlDriver;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.driver.TmuiDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.ConflictException;
import io.github.bitwisecook.bigip.errors.NotFoundException;
import io.github.bitwisecook.bigip.errors.StaleException;
import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.errors.IntegrityException;
import io.github.bitwisecook.bigip.model.Address;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.FixtureDevice;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class AdaptorTest {
    static final String POOL = "/P/checkout";
    static final String WEB1 = "/P/web1:8443";
    static final String WEB2 = "/P/web2:8443";

    /** An exchange that runs {@link #hook} one time, before the next request. */
    static final class Again implements Exchange {
        final FixtureDevice lab;
        final AtomicReference<Runnable> hook = new AtomicReference<>();

        Again(FixtureDevice lab) { this.lab = lab; }

        @Override
        public RestResponse send(RestRequest request) throws Exception {
            var now = hook.getAndSet(null);
            if (now != null) now.run();
            return lab.answer(request);
        }
    }

    static void anExchangeCanLoadFromTheDeviceThatCallsIt() {
        var nested = new AtomicInteger();
        try (var lab = fixture()) {
            var driver = new Again(lab);
            try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(driver))))) {
                Device device = adaptor.device("east-a");
                Key pool = device.key("ltm/pool", POOL);
                driver.hook.set(() -> nested.set(device.load(pool).size()));
                assert device.load(pool).size() == 1 && nested.get() == 1;
            }
        }
    }

    static void aCallEndsAfterTheProgramClosesTheAdaptor() throws Exception {
        try (var lab = fixture()) {
            var driver = new Again(lab);
            var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(driver))));
            Device device = adaptor.device("east-a");
            Key pool = device.key("ltm/pool", POOL);
            driver.hook.set(adaptor::close);
            assert device.load(pool).size() == 1;
        }
    }

    public static void main(String[] args) throws Exception {
        assertionsOn();
        aLoadGivesATypedView();
        aTransactionCommitsAndReverts();
        as3DraftingAndComparisonAreSeparate();
        aNamedEntryIsAddedOrDeleted();
        editsConvergePendingAndAStoredPreview();
        aDriverOfTheProgramCarriesASecret();
        theInputsOfAnIappGiveAWarning();
        aFailingDriverGivesNoAnswer();
        anInterruptEndsTheWaitAndNotTheRun();
        anInterruptBeforeTheAdmissionEndsTheRequest();
        theAsyncFormGivesTheSameOutcome();
        aCancelOfTheFutureStopsOnlyTheWait();
        aCancelBeforeTheAdmissionEndsTheRequest();
        aPreparedTransactionSwitchesOnCommitOrStops();
        anOwnerThatTrafficUsesChangesByCopyOrInPlace();
        aListOfDriversReadsAndWritesThroughItsFirstDriver();
        aCompositionKeepsItsChildrenAndReadsFreshByDefault();
        statisticsUseTheViewAndTheConfiguredTmctlDriver();
        scopedPersistenceUsesTheProtectedDriver();
        connectionsAndDriversCheckWhatTheyCarry();
        anArchiveResolvesItsPassphraseOnlyForAnEncryptedRead();
        anAdoptionIsAClaimInTheJournalAndWritesNothing();
        aClaimBlocksAnotherOwnerUntilItIsRelinquished();
        anAdoptionNeedsTheObjectAsReviewed();
        anExchangeCanLoadFromTheDeviceThatCallsIt();
        aCallEndsAfterTheProgramClosesTheAdaptor();
        System.out.println("adaptor: ok");
    }

    static void scopedPersistenceUsesTheProtectedDriver() throws Exception {
        assert Json.read("1") instanceof Long;
        assert Json.readExactIntegers("18446744073709551615").equals(new BigInteger("18446744073709551615"));
        var client = new PersistenceQuery.Client(Address.parse("192.0.2.10%0"));
        var node = new PersistenceQuery.Node(Address.parse("2001:db8::1"));
        var member = new PersistenceQuery.PoolMember("/Tenant/App/web", Address.parse("2001:db8::1%12"), 8443);
        var reads = new AtomicInteger();
        var incomplete = new AtomicBoolean();
        var move = new AtomicBoolean();
        var held = new AtomicBoolean();
        var entered = new CountDownLatch(1);
        var release = new CountDownLatch(1);
        var exchange = new Exchange() {
            @Override
            public boolean verifiesTls() { return true; }

            @Override
            public RestResponse send(RestRequest request) throws Exception {
                assert request.method().equals("POST") && request.target().equals("/mgmt/tm/util/bash");
                var command = (String) ((Map<?, ?>) Json.read(new String(request.body(), StandardCharsets.UTF_8)))
                    .get("utilCmdArgs");
                String text;
                if (command.contains("show sys version")) {
                    text = "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n";
                } else if (command.contains("list /cm device recursive self-device base-mac")) {
                    var ending = move.get() && reads.get() == 5 ? "02" : "01";
                    text = "cm device /Common/a {\n self-device true\n base-mac 02:00:00:00:00:" + ending + "\n}\n";
                } else {
                    int read = reads.incrementAndGet();
                    if (held.get()) {
                        entered.countDown();
                        assert release.await(5, TimeUnit.SECONDS);
                    }
                    String expected = switch (read) {
                        case 2 -> "node-addr 2001:db8::1";
                        case 3 -> "pool /Tenant/App/web node-addr 2001:db8::1%12 node-port 8443";
                        default -> "client-addr 192.0.2.10%0";
                    };
                    assert command.contains("show ltm persistence persist-records " + expected) : command;
                    boolean hasRecord = read == 2 || read == 3;
                    text = "Sys::Persistent Connections\n" + (hasRecord ? "opaque fixture row\n" : "")
                        + "Total records returned: " + (hasRecord || incomplete.get() ? 1 : 0) + "\n";
                }
                var answer = Json.write(Map.of("kind", "tm:util:bash:runstate",
                    "commandResult", text + "\n__bigip_shell_status=0\n"));
                return RestResponse.of(200, Map.of("Content-Type", List.of("application/json")),
                    answer.getBytes(StandardCharsets.UTF_8));
            }
        };
        var connection = Connection.shellOverRest(Connection.exchange(exchange));
        var drivers = Map.of("east-a", new TmshDriver(connection));
        try (var adaptor = Adaptor.open(drivers); var concurrent = AsyncAdaptor.open(drivers)) {
            var device = adaptor.device("east-a");
            var async = concurrent.device("east-a");
            var start = Instant.now();
            var first = device.persistenceCount(client);
            assert first.records().equals(BigInteger.ZERO) && first.query().equals(client);
            assert first.device().member().equals("baseMac:02:00:00:00:00:01")
                && first.device().version().equals("21.1.0.4") && first.device().build().equals("0.0.3");
            assert !first.readStartedAt().isBefore(start) && !first.readStartedAt().isAfter(Instant.now());
            var second = async.persistenceCount(node).get(5, TimeUnit.SECONDS);
            assert second.records().equals(BigInteger.ONE) && second.query().equals(node);
            var third = device.persistenceCount(member);
            assert third.records().equals(BigInteger.ONE) && third.query().equals(member);
            incomplete.set(true);
            try {
                device.persistenceCount(client);
                throw new AssertionError("Expected incomplete persistence evidence");
            } catch (IntegrityException failure) {
                assert failure.code().equals("bigip.persistence.reply");
            }
            incomplete.set(false);
            move.set(true);
            try {
                device.persistenceCount(client);
                throw new AssertionError("Expected changed physical member");
            } catch (IntegrityException failure) {
                assert failure.code().equals("bigip.device.identity-changed");
            }
            move.set(false);
            held.set(true);
            var pending = async.persistenceCount(client);
            try {
                assert entered.await(5, TimeUnit.SECONDS);
                assert pending.cancel(false) && pending.isCancelled();
            } finally {
                release.countDown();
            }
            assert reads.get() == 6;
        }
    }

    static void as3DraftingAndComparisonAreSeparate() {
        String declaration = """
            {"class":"ADC","schemaVersion":"3.50.0","Shop":{"class":"Tenant",
             "Web":{"class":"Application","template":"generic"}}}
            """;
        try (var lab = fixture();
             var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            try (var draft = device.as3Workload(declaration, "Shop", "payments", "shop")) {
                assert draft.requestId().equals("shop");
                assert !draft.preview().ready();
                try {
                    device.as3Workload(declaration, "Other", "payments", null).close();
                    throw new AssertionError("an absent tenant must fail");
                } catch (InvalidException expected) {
                    assert expected.code().equals("bigip.preview.path");
                }
                try {
                    draft.compare();
                    throw new AssertionError("AS3 comparison requires an AS3 route");
                } catch (BigipException expected) {
                    assert lab.writes() == 0;
                }
            }
        }
    }

    static void assertionsOn() {
        boolean on = false;
        assert on = true;
        if (!on) throw new AssertionError("Run with -ea");
    }

    static FixtureDevice fixture() {
        var members = new LinkedHashMap<String, Long>();
        members.put(WEB1, 2L);
        members.put(WEB2, 1L);
        return FixtureDevice.pool(POOL, members);
    }

    static void anArchiveResolvesItsPassphraseOnlyForAnEncryptedRead() throws Exception {
        var configured = System.getenv("BIGIP_ARCHIVE_FIXTURES");
        var fixtures = Path.of(configured == null ? "../bigip-archive-rs/fixtures" : configured);
        if (!Files.isDirectory(fixtures)) {
            System.out.println("archive passphrase: skipped, the pinned archive fixture directory is absent");
            return;
        }
        var asked = new AtomicInteger();
        var deny = new AtomicBoolean();
        var providers = Providers.inMemory().secrets(lookup -> {
            assert lookup.location().equals("archive-passphrase") && lookup.version().equals(Optional.of("v1"));
            asked.incrementAndGet();
            if (deny.get()) throw new IllegalStateException("private resolver message");
            return Optional.of(SecretValue.of(Files.readAllBytes(fixtures.resolve("sample.passphrase"))));
        });
        var token = SecretToken.named("archive-passphrase").withVersion("v1");
        var plain = new ArchiveDriver(Connection.file(fixtures.resolve("sample.ucs")));
        var encrypted = new ArchiveDriver(Connection.file(fixtures.resolve("sample-encrypted.ucs")))
            .withPassphrase(token);
        var bytes = new ArchiveDriver(
            Connection.bytes("snapshot", Files.readAllBytes(fixtures.resolve("sample-encrypted.ucs"))));
        var drivers = Map.of(
            "plain", plain.withFormat(ArchiveFormat.UCS).withPassphrase(token),
            "file", encrypted.withFormat(ArchiveFormat.UCS),
            "bytes", bytes.withPassphrase(token),
            "later", encrypted.withFormat(ArchiveFormat.UCS),
            "wrong", encrypted.withFormat(ArchiveFormat.QKVIEW));
        assert drivers.get("file").passphrase().equals(Optional.of(token));
        try (var adaptor = Adaptor.open(drivers, providers)) {
            assert presence(adaptor, "plain") == Presence.PRESENT;
            var wrong = expect(BigipException.class, () -> presence(adaptor, "wrong"));
            assert wrong.code().equals("bigip.archive.format") : wrong;
            assert asked.get() == 0;
            for (var authority : List.of("file", "bytes", "file")) {
                assert presence(adaptor, authority) == Presence.PRESENT;
            }
            assert asked.get() == 2;
            deny.set(true);
            var refused = expect(BigipException.class, () -> presence(adaptor, "later"));
            assert refused.code().equals("bigip.archive.decrypt") : refused;
            assert !refused.getMessage().contains("private resolver message") : refused;
        }
    }

    static Presence presence(Adaptor adaptor, String authority) {
        var device = adaptor.device(authority);
        var pool = device.key("ltm/pool", "/Common/web_pool");
        return device.load(LoadOptions.keys(pool)).observation(pool).orElseThrow().presence();
    }

    static long ratio(FixtureDevice lab, String member) { return lab.ratio(POOL, member).orElseThrow(); }

    static List<String> ratioPath(String member) { return List.of("members", member, "ratio"); }

    static <T extends Throwable> T expect(Class<T> type, Runnable call) {
        try {
            call.run();
        } catch (Throwable thrown) {
            if (type.isInstance(thrown)) return type.cast(thrown);
            throw new AssertionError("Expected " + type.getSimpleName() + ", got " + thrown, thrown);
        }
        throw new AssertionError("Expected " + type.getSimpleName());
    }

    static void expectCode(String code, Runnable call) {
        var error = expect(BigipException.class, call);
        assert error.code().equals(code) : "expected " + code + ", got " + error.code() + ": " + error.getMessage();
    }

    /** Which request a driver holds until the test releases it. */
    enum Hold { READ, WRITE }

    /**
     * A driver of the program: it gives each request to the fixture. After {@link #arm}, it holds
     * the next read or write until {@link #release}. A held read comes before the admission, and a
     * held write after it.
     */
    static final class Forward implements Exchange {
        final FixtureDevice device;
        final AtomicInteger calls = new AtomicInteger();
        final AtomicInteger writes = new AtomicInteger();
        final AtomicReference<Thread> lastThread = new AtomicReference<>();
        private final AtomicBoolean armed = new AtomicBoolean();
        private volatile Hold hold;
        private volatile CountDownLatch holding = new CountDownLatch(1);
        private volatile CountDownLatch released = new CountDownLatch(1);

        Forward(FixtureDevice device) { this.device = device; }

        /** Holds the next request of this kind. */
        void arm(Hold kind) {
            hold = kind;
            holding = new CountDownLatch(1);
            released = new CountDownLatch(1);
            armed.set(true);
        }

        /** Waits until the driver holds a request. */
        void awaitHolding() throws InterruptedException {
            if (!holding.await(10, TimeUnit.SECONDS)) throw new AssertionError("The driver held no request");
        }

        boolean held() { return holding.getCount() == 0; }

        void release() { released.countDown(); }

        @Override
        public RestResponse send(RestRequest request) throws Exception {
            calls.incrementAndGet();
            lastThread.set(Thread.currentThread());
            boolean write = !request.method().equals("GET");
            if (write) writes.incrementAndGet();
            if ((hold == Hold.WRITE) == write && armed.compareAndSet(true, false)) {
                holding.countDown();
                if (!released.await(10, TimeUnit.SECONDS)) throw new IllegalStateException("not released");
            }
            return device.answer(request);
        }

        @Override
        public boolean verifiesTls() { return true; }
    }

    static void aLoadGivesATypedView() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            Device device = adaptor.device("east-a");
            assert device.authority().equals("east-a");
            Key pool = device.key("ltm/pool", POOL);
            assert pool.kind().equals("ltm/pool") && pool.name().equals(POOL);

            var view = device.load(pool);
            assert view.size() == 1 && view.authority().equals("east-a");
            var observed = view.observation(pool).orElseThrow();
            assert observed.presence() == Presence.PRESENT;
            assert observed.source().equals("rest");
            var mode = observed.field("load-balancing-mode").orElseThrow();
            assert mode.state() == FieldState.KNOWN && mode.value().orElseThrow() instanceof Value.Text;
            assert observed.parts().size() == 2;
            var web1 = observed.parts().values().iterator().next();
            assert web1.value("ratio").orElseThrow().equals(new Value.Number(2));
            var members = (Value.Items) observed.value("members").orElseThrow();
            assert members.items().size() == 2 && members.items().get(0).equals(new Value.Text(WEB1));

            var nothing = expect(InvalidException.class,
                () -> device.load(new LoadOptions(List.of(), List.of(), List.of(), false, false)));
            assert nothing.code().equals("bigip.c.argument") && nothing.errorClass().equals("invalid");
            assert !nothing.retryable();
            expect(BigipException.class, () -> device.key("ltm/no-such-kind", "/P/x"));
        }
    }

    static void aTransactionCommitsAndReverts() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            var pool = device.key("ltm/pool", POOL);
            try (var draft = device.declaredWorkload("""
                    {"partition":"P","name":"shop","resources":[
                      {"kind":"tm:ltm:pool","properties":{"name":"web"}}
                    ]}
                    """, "payments", "shop")) {
                assert draft.requestId().equals("shop");
            }
            try (Transaction tx = device.transaction("change-1")) {
                assert tx.requestId().equals("change-1");
                tx.set(pool, ratioPath(WEB1), 5);
                expectCode("bigip.c.argument", () -> tx.set(pool, ratioPath(WEB1), (Value) null));

                var unread = tx.preview();
                assert !unread.ready() && unread.blockers().isEmpty();
                assert unread.json().contains("\"requirements\":[\"ltm pool " + POOL + "\"]") : unread.json();

                tx.load();
                var preview = tx.preview();
                assert preview.ready() && preview.changes().size() == 1;
                var change = preview.changes().get(0);
                assert change.classification().equals("managed_change");
                assert change.key().equals(new Key("ltm/pool", POOL));
                assert change.path().equals(ratioPath(WEB1));
                assert change.before().orElseThrow().equals(new Value.Number(2));
                assert change.operation().equals("set") && change.value().orElseThrow().equals(new Value.Number(5));
                assert preview.digest().length() == 64;
                assert tx.check().isEmpty();

                assert tx.run().isEmpty();
                var outcome = tx.commit();
                assert outcome.committed() && outcome.attempt().isPresent();
                assert ratio(lab, WEB1) == 5 && ratio(lab, WEB2) == 1;

                Run run = tx.run().orElseThrow();
                var found = adaptor.run(run.id());
                var status = found.status();
                assert status.state().equals("committed") && status.id().equals(run.id());
                assert outcome.run().id().equals(run.id());

                var reverted = outcome.revert();
                assert reverted.committed() && ratio(lab, WEB1) == 2;
            }
        }
    }

    static void aNamedEntryIsAddedOrDeleted() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            var pool = device.key("ltm/pool", POOL);
            var web3 = pool.part("ltm/pool/members", "/P/web3:8443");
            assert web3.parent().equals(Optional.of(pool)) && pool.parent().isEmpty();
            assert !web3.equals(new Key("ltm/pool", "/P/other").part("ltm/pool/members", web3.name()));

            // The key of a part from a view names the same member.
            var web1 = device.load(pool).observation(pool).orElseThrow().part(WEB1).orElseThrow().key();
            assert web1.equals(pool.part("ltm/pool/members", WEB1));
            try (var tx = device.transaction("members-1")) {
                tx.add(web3, Map.of("ratio", new Value.Number(5)));
                tx.delete(web1);
                tx.load();
                var preview = tx.preview();
                assert preview.ready();
                assert preview.changes().stream().map(Change::key).toList().equals(List.of(web3, web1));
                assert tx.commit().committed();
                assert ratio(lab, web3.name()) == 5 && ratio(lab, WEB2) == 1;
                assert device.load(pool).observation(pool).orElseThrow().part(WEB1).isEmpty();
            }
        }
    }

    static void editsConvergePendingAndAStoredPreview() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            var pool = device.key("ltm/pool", POOL);

            try (var later = device.transaction()) {
                later.converge(pool, Map.of("description", Desired.pending("the cloud address")));
                later.load();
                expectCode("bigip.preview.pending", later::qualify);
            }

            String stored;
            try (var planned = device.transaction("plan-1")) {
                planned.set(pool, ratioPath(WEB1), 7);
                planned.load();
                stored = planned.stored();
                assert stored.contains("\"digest\"");
            }

            try (var other = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
                var again = other.device("east-a");
                try (var restored = again.restore(stored)) {
                    var outcome = restored.commit();
                    assert outcome.committed() && ratio(lab, WEB1) == 7;
                }
                expect(BigipException.class, () -> again.restore("{\"version\":0}"));
            }
        }
    }

    static void aDriverOfTheProgramCarriesASecret() {
        try (var plain = fixture(); var lab = plain.verified()) {
            lab.addMonitor("/P/probe", 5);
            var driver = new Forward(lab);
            var resolved = new AtomicInteger();
            var providers = Providers.inMemory().secrets(lookup -> {
                if (!lookup.location().equals("probe-v1")) return Optional.empty();
                resolved.incrementAndGet();
                return Optional.of(SecretValue.of("dummy-one"));
            });
            try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(driver))), providers)) {
                var device = adaptor.device("east-a");
                var probe = device.key("ltm/monitor/http", "/P/probe");
                try (var tx = device.transaction()) {
                    tx.secret(probe, List.of("password"), SecretToken.named("probe-v1"));
                    tx.load();
                    var preview = tx.preview();
                    assert !preview.json().contains("dummy");
                    // No record gives the secret that it replaces, so the step has no inverse.
                    assert preview.irreversible().size() == 1 : preview.irreversible();
                    var step = preview.irreversible().get(0);
                    assert step.code().equals("bigip.preview.irreversible") : step.code();
                    assert step.getMessage().contains("password") : step.getMessage();
                    expectCode("bigip.qualify.irreversible", tx::commit);
                    assert resolved.get() == 0 : "a refused commit asks for no secret";
                    tx.acceptIrreversible();
                    tx.forbidIrreversible();
                    expectCode("bigip.call.irreversible", tx::commit);
                }
                try (var tx = device.transaction()) {
                    tx.secret(probe, List.of("password"), SecretToken.named("probe-v1"));
                    tx.acceptIrreversible();
                    var outcome = tx.commit();
                    assert outcome.committed() && lab.hasPassword("/P/probe");
                    assert driver.calls.get() > 0 && resolved.get() == 1;
                    assert driver.lastThread.get().isVirtual() : "the driver runs on a virtual thread";
                    expectCode("bigip.revert.irreversible", outcome::revert);
                }
            }
        }
    }

    static void theInputsOfAnIappGiveAWarning() {
        // A device with no iApp service and no AS3, and a folder for the service.
        Exchange exchange = request -> RestResponse.of(request.target().matches(".*(/application/service/|~appsvcs).*") ? 404 : 200,
            Map.of("Content-Type", List.of("application/json")), "{\"fullPath\":\"/P\"}".getBytes(StandardCharsets.UTF_8));
        try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(exchange))))) {
            var device = adaptor.device("east-a");
            var service = device.key("sys/application/service", "/P/shop.app/shop");
            try (var tx = device.transaction()) {
                tx.set(service, List.of("review"), "{\"path\":\"/P/web\",\"generation\":5}");
                tx.secret(service, List.of("parameters"), new SecretToken("inputs", Optional.empty(), Optional.of("v1")));
                tx.load();
                var preview = tx.preview();
                assert preview.blockerCodes().isEmpty() : preview.blockerCodes();
                assert preview.warnings().size() == 1 : preview.warnings();
                var warning = preview.warnings().get(0);
                assert warning.getMessage().contains("a double quote or a backslash") : warning.getMessage();
            }
        }
    }

    static void aFailingDriverGivesNoAnswer() {
        var failure = new java.io.IOException("no route to the dummy device");
        Exchange broken = request -> {
            throw failure;
        };
        try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(broken))))) {
            var device = adaptor.device("east-a");
            var pool = device.key("ltm/pool", POOL);
            var error = expect(BigipException.class, () -> device.load(pool));
            assert error.getCause() == failure : "the exception of the driver is the cause";
            assert !error.getMessage().contains("dummy device") : "its text is not in the message";
        }
    }

    static Transaction lateChange(Device device, Key pool) {
        var tx = device.transaction("late");
        tx.set(pool, ratioPath(WEB1), 6);
        return tx;
    }

    static void anInterruptEndsTheWaitAndNotTheRun() throws Exception {
        try (var lab = fixture()) {
            var driver = new Forward(lab);
            try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(driver))))) {
                var device = adaptor.device("east-a");
                var pool = device.key("ltm/pool", POOL);
                try (var tx = lateChange(device, pool)) {
                    driver.arm(Hold.WRITE);
                    var interrupter = interruptWhenHeld(driver, Thread.currentThread());
                    expect(CancellationException.class, tx::commit);
                    assert Thread.interrupted() : "the interrupt flag stays";
                    interrupter.join();
                    driver.release();

                    var run = waitForRun(tx);
                    var outcome = run.outcome();
                    assert outcome.committed() && ratio(lab, WEB1) == 6;
                    assert lab.commits() == 1;
                }
            }
        }
    }

    /** Interrupts the waiter when the driver holds a request. */
    static Thread interruptWhenHeld(Forward driver, Thread waiter) {
        return Thread.ofVirtual().start(() -> {
            try {
                driver.awaitHolding();
            } catch (InterruptedException stop) {
                return;
            }
            waiter.interrupt();
        });
    }

    /** Waits for the work that a cancel stopped, and checks that it sent nothing and has no run. */
    static void expectNoRun(FixtureDevice lab, Forward driver, java.util.function.Supplier<Optional<?>> run)
        throws InterruptedException {
        Thread.sleep(300);
        assert run.get().isEmpty() : "a cancel before the admission gives no run";
        assert lab.commits() == 0 && lab.writes() == 0 && driver.writes.get() == 0 : "nothing is sent";
    }

    static void anInterruptBeforeTheAdmissionEndsTheRequest() throws Exception {
        try (var lab = fixture()) {
            var driver = new Forward(lab);
            try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(driver))))) {
                var device = adaptor.device("east-a");
                var pool = device.key("ltm/pool", POOL);
                try (var tx = lateChange(device, pool)) {
                    driver.arm(Hold.READ);
                    var interrupter = interruptWhenHeld(driver, Thread.currentThread());
                    expect(CancellationException.class, tx::commit);
                    assert Thread.interrupted() : "the interrupt flag stays";
                    interrupter.join();
                    driver.release();
                    expectNoRun(lab, driver, tx::run);
                    assert ratio(lab, WEB1) == 2;
                }
            }
        }
    }

    static Run waitForRun(Transaction tx) throws InterruptedException {
        for (int i = 0; i < 200; i++) {
            var run = tx.run();
            if (run.isPresent()) return run.get();
            Thread.sleep(10);
        }
        throw new AssertionError("The run was not admitted");
    }

    static void theAsyncFormGivesTheSameOutcome() throws Exception {
        try (var lab = fixture(); var adaptor = AsyncAdaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            var pool = device.key("ltm/pool", POOL);
            var view = device.load(LoadOptions.keys(pool)).get(10, TimeUnit.SECONDS);
            assert view.observation(pool).orElseThrow().presence() == Presence.PRESENT;
            try (var draft = device.declaredWorkload("""
                    {"partition":"P","name":"shop","resources":[
                      {"kind":"tm:ltm:pool","properties":{"name":"web"}}
                    ]}
                    """, "payments", "shop")) {
                assert draft.requestId().equals("shop");
            }
            try (var tx = device.transaction("async-1")) {
                tx.set(pool, ratioPath(WEB1), 9);
                var thread = new AtomicReference<Thread>();
                AsyncOutcome outcome = tx.load()
                    .thenCompose(loaded -> tx.commit())
                    .whenComplete((done, failure) -> thread.set(Thread.currentThread()))
                    .get(10, TimeUnit.SECONDS);
                assert outcome.committed() && ratio(lab, WEB1) == 9;
                assert thread.get().isVirtual() : "a stage of the program runs on the executor";
                var status = outcome.run().status().get(10, TimeUnit.SECONDS);
                assert status.state().equals("committed");
                var reverted = outcome.revert().get(10, TimeUnit.SECONDS);
                assert reverted.committed() && ratio(lab, WEB1) == 2;
                var found = adaptor.run(outcome.run().id()).get(10, TimeUnit.SECONDS);
                assert found.id().equals(outcome.run().id());
                assert adaptor.recover().get(10, TimeUnit.SECONDS).isEmpty();
            }
            try (var tx = device.transaction()) {
                tx.converge(pool, Map.of("description", Desired.pending("later")));
                try {
                    tx.load().thenCompose(loaded -> tx.qualify()).get(10, TimeUnit.SECONDS);
                    throw new AssertionError("Qualify accepted a pending value");
                } catch (ExecutionException failed) {
                    assert failed.getCause() instanceof BigipException error
                        && error.code().equals("bigip.preview.pending") : failed;
                }
            }
        }
    }

    static AsyncRun waitForRun(io.github.bitwisecook.bigip.adaptor.AsyncTransaction tx) throws InterruptedException {
        for (int i = 0; i < 200; i++) {
            var run = tx.run();
            if (run.isPresent()) return run.get();
            Thread.sleep(10);
        }
        throw new AssertionError("The run was not admitted");
    }

    static void aCancelOfTheFutureStopsOnlyTheWait() throws Exception {
        try (var lab = fixture()) {
            var driver = new Forward(lab);
            try (var adaptor = AsyncAdaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(driver))))) {
                var device = adaptor.device("east-a");
                var pool = device.key("ltm/pool", POOL);
                try (var tx = device.transaction("cancel-1")) {
                    tx.set(pool, ratioPath(WEB1), 4);
                    driver.arm(Hold.WRITE);
                    var commit = tx.commit();
                    driver.awaitHolding();
                    assert commit.cancel(true) && commit.isCancelled();
                    driver.release();
                    var outcome = waitForRun(tx).outcome().get(10, TimeUnit.SECONDS);
                    assert outcome.committed() && ratio(lab, WEB1) == 4;
                    assert lab.commits() == 1 : "the run commits once";
                }
                try (var tx = device.transaction("timeout-1")) {
                    tx.set(pool, ratioPath(WEB2), 3);
                    driver.arm(Hold.WRITE);
                    var commit = tx.commit();
                    driver.awaitHolding();
                    try {
                        commit.orTimeout(50, TimeUnit.MILLISECONDS).get(10, TimeUnit.SECONDS);
                        throw new AssertionError("The wait did not end at its limit");
                    } catch (ExecutionException limit) {
                        assert limit.getCause() instanceof TimeoutException : limit;
                    }
                    driver.release();
                    var run = waitForRun(tx);
                    assert run.outcome().get(10, TimeUnit.SECONDS).committed() && ratio(lab, WEB2) == 3;
                    assert lab.commits() == 2 : "the run commits once";
                }
            }
        }
    }

    static void aCancelBeforeTheAdmissionEndsTheRequest() throws Exception {
        try (var lab = fixture()) {
            var driver = new Forward(lab);
            try (var adaptor = AsyncAdaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(driver))))) {
                var device = adaptor.device("east-a");
                var pool = device.key("ltm/pool", POOL);
                try (var tx = device.transaction("early-cancel")) {
                    tx.set(pool, ratioPath(WEB1), 7);
                    driver.arm(Hold.READ);
                    var commit = tx.commit();
                    driver.awaitHolding();
                    assert commit.cancel(true) && commit.isCancelled();
                    driver.release();
                    expectNoRun(lab, driver, tx::run);
                }
                try (var tx = device.transaction("early-timeout")) {
                    tx.set(pool, ratioPath(WEB1), 8);
                    driver.arm(Hold.READ);
                    try {
                        tx.commit().orTimeout(50, TimeUnit.MILLISECONDS).get(10, TimeUnit.SECONDS);
                        throw new AssertionError("The wait did not end at its limit");
                    } catch (ExecutionException limit) {
                        assert limit.getCause() instanceof TimeoutException : limit;
                    }
                    assert driver.held() : "the limit passed during the read";
                    driver.release();
                    expectNoRun(lab, driver, tx::run);
                }
                assert ratio(lab, WEB1) == 2;
            }
        }
    }

    static void aPreparedTransactionSwitchesOnCommitOrStops() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            lab.addPortal("/P/portal");
            var device = adaptor.device("east-a");
            var pool = device.key("ltm/pool", POOL);
            var item = device.key("apm/policy/policy-item", "/P/portal_ent");

            try (var tx = device.transaction()) {
                tx.set(item, List.of("caption"), "Begin");
                tx.set(pool, ratioPath(WEB1), 7);
                tx.setHoldLimit(120);
                try (Prepared prepared = tx.prepare()) {
                    assert prepared.preview().ready();
                    var state = prepared.run().status().state();
                    assert state.equals("prepared") : state;
                    assert ratio(lab, WEB1) == 2 && lab.locks() == 6 : lab.locks();
                    var outcome = prepared.commit();
                    assert outcome.committed();
                    assert ratio(lab, WEB1) == 7 && lab.locks() == 0 : lab.locks();
                    // A commit uses the handle up.
                    expectCode("bigip.prepare.done", prepared::stop);
                }
            }

            // A stop gives up the locks and leaves traffic alone.
            try (var tx = device.transaction()) {
                tx.set(item, List.of("caption"), "Again");
                tx.set(pool, ratioPath(WEB1), 3);
                try (var prepared = tx.prepare()) {
                    var status = prepared.stop();
                    assert status.state().equals("stopped") && status.cause().isPresent() : status;
                    assert ratio(lab, WEB1) == 7 && lab.locks() == 0 : lab.locks();
                }
            }
            try (var tx = device.transaction()) {
                expect(IllegalArgumentException.class, () -> tx.setHoldLimit(-1));
            }
        }
    }

    static void anOwnerThatTrafficUsesChangesByCopyOrInPlace() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            lab.addPortal("/P/portal");
            lab.serve("/P/vs", "/P/portal");
            var device = adaptor.device("east-a");
            var item = device.key("apm/policy/policy-item", "/P/portal_ent");
            var profile = device.key("apm/profile/access", "/P/portal");

            try (var tx = device.transaction()) {
                tx.set(item, List.of("caption"), "Begin");
                var refused = expect(InvalidException.class, () -> tx.activation(profile, "maybe"));
                assert refused.getMessage().contains("maybe") : refused.getMessage();
                tx.activation(profile, "in-place");
                tx.load();
                var preview = tx.preview();
                assert preview.ready() : preview.blockerCodes();
                assert preview.inPlace().size() == 1 : preview.inPlace();
                var owner = preview.inPlace().get(0);
                assert owner.code().equals("bigip.activation.in-place") : owner.code();
                assert owner.getMessage().contains("before the switch") : owner.getMessage();
                assert tx.commit().committed();
                // In place: the virtual server keeps the profile, with no copy.
                assert lab.virtualProfiles("/P/vs") == 2 : lab.virtualProfiles("/P/vs");
            }

            assert device.presentCopy(profile).isEmpty();

            // An edit of an original can follow its copy.
            try (var tx = device.transaction()) {
                tx.activation(profile, "copy");
                tx.set(item, List.of("caption"), "First");
                tx.load();
                assert tx.commit().committed();
            }
            var copy = device.presentCopy(profile).orElseThrow();
            assert copy.key().name().startsWith("/P/portal_g") && !copy.version().isEmpty() : copy;
            try (var tx = device.transaction()) {
                tx.followCopies();
                tx.set(item, List.of("caption"), "Second");
                tx.load();
                assert tx.preview().ready() : tx.preview().blockerCodes();
            }

            // A kind without a choice of activation is a blocker.
            try (var tx = device.transaction()) {
                tx.activation(device.key("ltm/pool", POOL), "copy");
                tx.load();
                var codes = tx.preview().blockerCodes();
                assert codes.equals(List.of("bigip.activation.kind")) : codes;
            }
        }
    }

    static void aCompositionKeepsItsChildrenAndReadsFreshByDefault() throws Exception {
        try (var lab = fixture()) {
            var exchange = new Forward(lab);
            var leaves = List.of(new RestDriver(Connection.exchange(exchange)),
                                 new TmshDriver(Connection.fixture(lab)));
            var age = Duration.ofMinutes(1);
            try (var ordered = Driver.ordered(leaves); var cache = ordered.cached(age, 1_000_000);
                 var adaptor = Adaptor.open(Map.of("east-a", cache));
                 var async = AsyncAdaptor.open(Map.of("east-a", cache))) {
                expect(UnsupportedOperationException.class, cache::connection);
                // The cache retained the list. Both adaptors retained the cache.
                ordered.close();
                cache.close();

                var device = adaptor.device("east-a");
                var options = LoadOptions.keys(device.key("ltm/pool", POOL));
                int before = exchange.calls.get();
                assert device.loadKept(options, age).size() == 1;
                int first = exchange.calls.get();
                assert first > before;
                assert device.loadKept(options, age).size() == 1 && exchange.calls.get() == first;
                assert device.load(options).size() == 1 && exchange.calls.get() > first;
                expect(IllegalArgumentException.class, () -> device.loadKept(options, Duration.ofNanos(-1)));

                var asyncDevice = async.device("east-a");
                before = exchange.calls.get();
                assert asyncDevice.loadKept(options, age).get(5, TimeUnit.SECONDS).size() == 1;
                first = exchange.calls.get();
                assert first > before;
                assert asyncDevice.loadKept(options, age).get(5, TimeUnit.SECONDS).size() == 1;
                assert exchange.calls.get() == first;
                assert asyncDevice.load(options).get(5, TimeUnit.SECONDS).size() == 1;
                assert exchange.calls.get() > first && lab.writes() == 0;
            }
        }
        expect(IllegalArgumentException.class, () -> Driver.ordered(List.of()));
    }

    static void aListOfDriversReadsAndWritesThroughItsFirstDriver() {
        try (var lab = fixture()) {
            var driver = new Forward(lab);
            var drivers = List.of(new TmshDriver(Connection.fixture(lab)), new RestDriver(Connection.exchange(driver)));
            try (var adaptor = Adaptor.open(Map.of("east-a", drivers))) {
                var device = adaptor.device("east-a");
                var pool = device.key("ltm/pool", POOL);

                // The first driver answers, and gives each field that it reads.
                var view = device.load(pool);
                var observed = view.observation(pool).orElseThrow();
                assert observed.source().equals("tmsh");
                var name = observed.fields().keySet().iterator().next();
                assert observed.sourceOf(name).equals("tmsh");
                assert observed.sources().isEmpty();
                for (var difference : view.differences()) {
                    assert difference.source().equals("tmsh") && !difference.others().isEmpty();
                    var others = view.observation(difference.key()).map(o -> o.differences().get(difference.field()));
                    assert others.isEmpty() || others.get().equals(difference.others());
                }

                // tmsh carries the whole change, so it is one switch and has no groups.
                try (var tx = device.transaction("ordered-1")) {
                    tx.set(pool, ratioPath(WEB1), 5);
                    tx.load();
                    assert tx.preview().groups().isEmpty();
                    tx.acceptOrdered();
                    var outcome = tx.commit();
                    assert outcome.committed() && ratio(lab, WEB1) == 5;
                    // REST only read the version and the base MAC, to prove that both reach one device.
                    assert driver.writes.get() == 0 : "REST wrote " + driver.writes.get();
                    assert driver.calls.get() == 2 : "REST sent " + driver.calls.get();
                    outcome.acceptOrdered();
                }
            }
            var archive = new ArchiveDriver(Connection.bytes("a.scf", new byte[0]));
            expectCode("bigip.adaptor.drivers",
                () -> Adaptor.open(Map.of("east-a", List.of(new RestDriver(Connection.fixture(lab)), archive))));
            expect(NullPointerException.class,
                () -> Adaptor.open(Map.of("east-a", java.util.Arrays.asList(new TmshDriver(Connection.fixture(lab)), null))));
            expectCode("bigip.adaptor.drivers", () -> Adaptor.open(Map.of("east-a", List.<Driver>of())));
            // A map can hold a driver and a list.
            Map<String, Iterable<? extends Driver>> mixed = Map.of(
                "east-a", new RestDriver(Connection.fixture(lab)),
                "east-b", List.of(new TmshDriver(Connection.fixture(lab)), new RestDriver(Connection.fixture(lab))));
            try (var adaptor = Adaptor.open(mixed)) {
                var pool = adaptor.device("east-b").key("ltm/pool", POOL);
                assert adaptor.device("east-b").load(pool).observation(pool).orElseThrow().source().equals("tmsh");
                assert adaptor.device("east-a").load(pool).observation(pool).orElseThrow().source().equals("rest");
            }
        }
    }

    static void connectionsAndDriversCheckWhatTheyCarry() {
        try (var lab = fixture()) {
            var fixture = Connection.fixture(lab);
            var https = Connection.https("bigip.example:443", "admin");
            var rest = new RestDriver(https);
            var both = rest.withTmui(new TmuiDriver(https));
            assert rest.tmui().isEmpty() && both.tmui().isPresent() && both.connection() == https;
            var tmsh = new TmshDriver(fixture).withShell(fixture);
            assert tmsh.shell().isPresent() && tmsh.asm().isEmpty() && tmsh.tmui().isEmpty();
            expectCode("bigip.connection.authority", () -> Connection.https("not a host:xx", "admin"));
            for (var ca : List.of(CaCertificates.ofPem("no certificate"), CaCertificates.ofFile(Path.of("missing.pem")))) {
                expectCode("bigip.connection.ca", () -> Connection.https("bigip.example", "admin", ca));
            }
            expectCode("bigip.connection.carrier", () -> Connection.asmShell(fixture));
            var archive = Connection.bytes("a.scf", new byte[0]);
            expectCode("bigip.connection.carrier", () -> Adaptor.open(Map.of("east-a", new RestDriver(archive))));
            expect(NullPointerException.class, () -> new RestDriver(null));
            expect(NullPointerException.class, () -> Providers.inMemory().credentials(null));
        }
        // No port listens on 127.0.0.1:1, so each login asks for the password and then fails. A
        // connection keeps the first credentials function that it gets, so each case has its own.
        expectCode("bigip.credentials.none", () -> loadThrough(closed(), Providers.inMemory()));
        var asked = new java.util.concurrent.ConcurrentLinkedQueue<String>();
        var threads = new java.util.concurrent.ConcurrentLinkedQueue<Boolean>();
        var none = Providers.inMemory().credentials((authority, account) -> {
            asked.add(authority + " " + account);
            threads.add(Thread.currentThread().isVirtual());
            return Optional.empty();
        });
        expectCode("bigip.credentials.failed", () -> loadThrough(closed(), none));
        expectCode("bigip.credentials.failed", () -> loadThrough(closed().withAccount("reader"), none));
        // Each login asks again, so a rotation needs no new connection.
        assert asked.stream().distinct().toList().equals(List.of("127.0.0.1:1 admin", "127.0.0.1:1 reader")) : asked;
        assert !threads.contains(false) : "the function runs on a virtual thread";
        var broken = Providers.inMemory().credentials((authority, account) -> {
            throw new IllegalStateException("the vault is sealed");
        });
        expectCode("bigip.credentials.failed", () -> loadThrough(closed(), broken));
        var given = Providers.inMemory().credentials((authority, account) -> Optional.of(SecretValue.of("dummy-one")));
        expectCode("bigip.transport.not-sent", () -> loadThrough(closed(), given));
    }

    /** HTTPS to a port where nothing listens. */
    static Connection closed() { return Connection.https("127.0.0.1:1", "admin"); }

    /** Loads a pool through the REST driver of a connection. */
    static void loadThrough(Connection connection, Providers providers) {
        try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(connection)), providers)) {
            var device = adaptor.device("east-a");
            device.load(device.key("ltm/pool", POOL));
        }
    }

    static void statisticsUseTheViewAndTheConfiguredTmctlDriver() throws Exception {
        var shellCalls = new AtomicInteger();
        var connection = Connection.exchange(request -> {
            String body = switch (request.target()) {
                case "/mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true" -> {
                    assert request.method().equals("GET");
                    yield """
                        {"fullPath":"/P/service","generation":9}
                        """;
                }
                case "/mgmt/tm/auth/user/stat-reader" -> {
                    assert request.method().equals("GET");
                    yield """
                        {"partitionAccess":[{"name":"all-partitions","role":"admin"}]}
                        """;
                }
                case "/mgmt/tm/util/bash" -> {
                    assert request.method().equals("POST");
                    shellCalls.incrementAndGet();
                    yield """
                        {"kind":"tm:util:bash:runstate","commandResult":"name,clientside.pkts_in,clientside.pkts_out\\n/P/service,9007199254740993,bad\\n/P/unseen,1,2\\n__bigip_shell_status=0\\n"}
                        """;
                }
                default -> throw new AssertionError("Unexpected route " + request.target());
            };
            return RestResponse.of(200, Map.of("Content-Type", List.of("application/json")),
                body.getBytes(StandardCharsets.UTF_8));
        }).withAccount("stat-reader");
        var rest = new RestDriver(connection);
        var tmctl = new TmctlDriver(Connection.shellOverRest(connection));
        var drivers = Map.of("east-a", List.of(tmctl, rest), "east-b", List.of(rest));
        String sync;
        try (var adaptor = Adaptor.open(drivers)) {
            var device = adaptor.device("east-a");
            var view = device.load(device.key("ltm/virtual", "/P/service"));
            expect(IllegalArgumentException.class, () -> device.statistics(
                new View(view.authority(), view.observations(), view.differences()), "ltm/virtual"));
            expectCode("bigip.key.invalid", () -> adaptor.device("east-b").statistics(view, "ltm/virtual"));
            assert shellCalls.get() == 0;
            sync = device.statistics(view, "ltm/virtual");
            assert sync.contains("\"source\":\"tmctl\"");
            assert sync.contains("\"ltm/virtual#clientside.pkts-in\":9007199254740993");
            assert sync.contains("\"epoch\":null") && sync.contains("\"time_unix_ns\":null");
            assert sync.contains("/P/unseen") && sync.contains("\"text\":\"bad\"");
        }
        try (var adaptor = AsyncAdaptor.open(drivers)) {
            var device = adaptor.device("east-a");
            var view = device.load(device.key("ltm/virtual", "/P/service")).get(10, TimeUnit.SECONDS);
            assert sync.equals(device.statistics(view, "ltm/virtual").get(10, TimeUnit.SECONDS));
        }
        assert shellCalls.get() == 2;
    }

    static Adoption shop() { return Adoption.of("shop", "ops", "CHG-1").managed("members"); }

    static void anAdoptionIsAClaimInTheJournalAndWritesNothing() throws Exception {
        var journal = Files.createTempDirectory("bigip-adopt");
        try (var lab = fixture()) {
            long before = lab.writes();
            try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))), Providers.journal(journal))) {
                var device = adaptor.device("east-a");
                var pool = device.key("ltm/pool", POOL);
                var review = device.load(pool);
                var claims = device.adopt(List.of(pool), shop().expected(review));
                assert claims.size() == 1;
                var claim = claims.get(0);
                assert claim.owner().equals("shop") && claim.managed().equals(List.of("members"));
                assert claim.actor().equals("ops") && claim.approval().equals("CHG-1");
                assert claim.key().equals(pool) && claim.authority().equals("east-a");
                assert claim.revision().isPresent() && !claim.digest().isEmpty() && claim.at() > 0;
                try (var later = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))), Providers.journal(journal))) {
                    assert later.device("east-a").claims(List.of(pool)).equals(List.of(Optional.of(claim)));
                }
                expect(IllegalArgumentException.class, () -> device.adopt(List.of(pool),
                    shop().expected(new io.github.bitwisecook.bigip.adaptor.View("east-a", Map.of(), List.of()))));
            }
            assert lab.writes() == before : "an adoption writes nothing";
        }
        try (var adaptor = AsyncAdaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(fixture()))))) {
            var device = adaptor.device("east-a");
            var pool = device.key("ltm/pool", POOL);
            var claims = device.adopt(List.of(pool), Adoption.of("shop", "ops", "CHG-1")).get(10, TimeUnit.SECONDS);
            assert claims.get(0).managed().isEmpty();
            assert device.claims(List.of(pool)).equals(List.of(Optional.of(claims.get(0))));
        }
    }

    static void aClaimBlocksAnotherOwnerUntilItIsRelinquished() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            var pool = device.key("ltm/pool", POOL);
            device.adopt(List.of(pool), shop());
            for (var owner : java.util.Arrays.asList(null, "billing")) {
                try (var tx = device.transaction()) {
                    if (owner != null) tx.setOwner(owner);
                    tx.set(pool, ratioPath(WEB1), 5);
                    tx.load();
                    assert tx.preview().blockerCodes().equals(List.of("bigip.ownership.other"))
                        : tx.preview().blockerCodes();
                    var refused = expect(ConflictException.class, tx::commit);
                    assert refused.code().equals("bigip.ownership.other") : refused.code();
                }
            }
            expect(ConflictException.class, () -> device.adopt(List.of(pool), Adoption.of("billing", "ops", "CHG-1")));
            assert ratio(lab, WEB1) == 2;
            try (var tx = device.transaction()) {
                tx.setOwner("shop");
                tx.set(pool, ratioPath(WEB1), 5);
                assert tx.commit().committed() && ratio(lab, WEB1) == 5;
            }
            var gone = device.relinquish(List.of(pool), "shop", "ops", "CHG-2");
            assert gone.size() == 1 && gone.get(0).owner().equals("shop");
            assert device.claims(List.of(pool)).equals(List.of(Optional.empty()));
            expectCode("bigip.ownership.none", () -> device.relinquish(List.of(pool), "shop", "ops", "CHG-2"));
        }
    }

    static void anAdoptionNeedsTheObjectAsReviewed() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            var pool = device.key("ltm/pool", POOL);
            var review = device.load(pool);
            try (var tx = device.transaction()) {
                tx.set(pool, ratioPath(WEB1), 7);
                tx.commit();
            }
            var stale = expect(StaleException.class, () -> device.adopt(List.of(pool), shop().expected(review)));
            assert stale.code().equals("bigip.adopt.changed");
            var absent = expect(NotFoundException.class,
                () -> device.adopt(List.of(device.key("ltm/pool", "/P/none")), shop()));
            assert absent.code().equals("bigip.adopt.absent");
            var invalid = expect(InvalidException.class,
                () -> device.adopt(List.of(pool), Adoption.of("shop", "ops", "")));
            assert invalid.code().equals("bigip.adopt.invalid");
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Comparator;
import java.util.List;
import java.util.Map;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor;
import io.github.bitwisecook.bigip.adaptor.AsyncEstate;
import io.github.bitwisecook.bigip.adaptor.CheckedEstate;
import io.github.bitwisecook.bigip.adaptor.EstateStageOutcome;
import io.github.bitwisecook.bigip.adaptor.EstateStageStatus;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.errors.ConflictException;
import io.github.bitwisecook.bigip.errors.InDoubtException;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.FixtureDevice;

public class EstateStageTest {
    private static final String POOL = "/P/checkout";
    private static final String MEMBER = "/P/web1:8443";
    private static final List<String> AUTHORITIES = List.of("east-a", "east-b");

    public static void main(String[] args) throws Exception {
        try (var fixture = new Fixture()) {
            try (var adaptor = fixture.open(); var estate = adaptor.estate()) {
                try (var stage = draft(adaptor, estate, "stop", 8)) {
                    var preview = stage.preview();
                    assert preview.contains("mixed-versions") && preview.contains("east-b") : preview;
                    assert fixture.eastA.writes() == 0 && fixture.eastB.writes() == 0;
                    try (var prepared = stage.prepare()) {
                        assert prepared.id().equals(stage.id());
                        var status = estate.status(stage.id());
                        assert status.state().equals("prepared") && !status.decided() : status;
                        assert status.participants().stream().map(EstateStageStatus.Participant::name).toList().equals(AUTHORITIES);
                        var stopped = prepared.stop();
                        assert stopped.state().equals("aborted") && !stopped.decided() : stopped;
                        assert estate.status(stage.id()).equals(stopped);
                        try {
                            prepared.commit();
                            throw new AssertionError("a stopped prepared stage committed");
                        } catch (ConflictException expected) {
                            assert expected.details().code().equals("bigip.prepare.done") : expected;
                        }
                    }
                }
                fixture.ratios(2, 2);

                try (var stage = draft(adaptor, estate, "commit", 6); var prepared = stage.prepare()) {
                    var results = prepared.commit();
                    assert results.stream().map(EstateStageOutcome::name).toList().equals(AUTHORITIES) : results;
                    assert results.stream().allMatch(item -> item.committed() && !item.run().isEmpty()
                        && item.attempt().isPresent()) : results;
                    var status = estate.status(stage.id());
                    assert status.state().equals("committed") && status.decided() : status;
                }
                fixture.ratios(6, 6);
            }

            String id;
            try (var adaptor = fixture.open(); var estate = adaptor.estate();
                    var stage = draft(adaptor, estate, "lost-switch", 9); var prepared = stage.prepare()) {
                id = stage.id();
                fixture.dropSwitch.set(true);
                try {
                    prepared.commit();
                    throw new AssertionError("the lost switch reply did not interrupt the wait");
                } catch (InDoubtException expected) {
                    assert !fixture.dropSwitch.get();
                }
            }
            fixture.ratios(9, 6);
            int earlier = fixture.eastA.commits();
            try (var adaptor = fixture.open(); var estate = adaptor.estate()) {
                var before = estate.status(id);
                assert before.decided() && before.state().equals("decided") : before;
                var after = estate.recover().stream().filter(stage -> stage.id().equals(id)).findFirst().orElseThrow();
                assert after.state().equals("committed") && after.decided() : after;
                assert estate.status(id).equals(after);
            }
            fixture.ratios(9, 9);
            assert fixture.eastA.commits() == earlier : "recovery repeated a switch";
            cancelBeforeResultDelivery(fixture);
            fixture.ratios(9, 9);
        }
    }

    private static void cancelBeforeResultDelivery(Fixture fixture) throws Exception {
        var completions = new LinkedBlockingQueue<Runnable>();
        String id;
        try (var adaptor = AsyncAdaptor.open(fixture.drivers(), Providers.journal(fixture.journal), completions::add);
                var estate = adaptor.estate();
                var stage = estate.stage("checkout", "cancel-prepare-wait", AUTHORITIES, AsyncEstate.FailurePolicy.HOLD)) {
            id = stage.id();
            for (var authority : AUTHORITIES) {
                var device = adaptor.device(authority);
                try (var draft = device.transaction()) {
                    draft.set(device.key("ltm/pool", POOL), List.of("members", MEMBER, "ratio"), 10L);
                    stage.use(draft);
                }
            }
            var pending = stage.prepare();
            var deliver = completions.poll(15, TimeUnit.SECONDS);
            assert deliver != null : "prepare did not reach completion";
            assert pending.cancel(false);
            deliver.run();
            assert pending.isCancelled();
        }
        try (var adaptor = fixture.open(); var estate = adaptor.estate()) {
            var before = estate.status(id);
            assert before.state().equals("prepared") && !before.decided() : before;
            var recovered = estate.recover().stream().filter(stage -> stage.id().equals(id)).findFirst().orElseThrow();
            assert recovered.state().equals("aborted") && !recovered.decided() : recovered;
        }
    }

    private static CheckedEstate.Stage draft(Adaptor adaptor, CheckedEstate estate, String name, long ratio) {
        var stage = estate.stage("checkout", name, AUTHORITIES, AsyncEstate.FailurePolicy.HOLD);
        try {
            for (var authority : AUTHORITIES) {
                var device = adaptor.device(authority);
                try (var draft = device.transaction()) {
                    draft.set(device.key("ltm/pool", POOL), List.of("members", MEMBER, "ratio"), ratio);
                    stage.use(draft);
                }
            }
            return stage;
        } catch (RuntimeException | Error failure) {
            stage.close();
            throw failure;
        }
    }

    private static final class Fixture implements AutoCloseable {
        private final Path journal = Files.createTempDirectory("bigip-estate-stage-");
        private final FixtureDevice eastA = FixtureDevice.pool(POOL, Map.of(MEMBER, 2L));
        private final FixtureDevice eastB = FixtureDevice.pool(POOL, Map.of(MEMBER, 2L));
        private final AtomicBoolean dropSwitch = new AtomicBoolean();

        Fixture() throws IOException {}

        Adaptor open() { return Adaptor.open(drivers(), Providers.journal(journal)); }

        Map<String, RestDriver> drivers() {
            var connection = Connection.exchange(request -> {
                var reply = eastA.answer(request);
                if (request.method().equals("PATCH") && request.target().startsWith("/mgmt/tm/transaction/")
                        && dropSwitch.compareAndSet(true, false)) {
                    throw new IOException("fixture lost the switch reply");
                }
                return reply;
            });
            return Map.of("east-a", new RestDriver(connection),
                "east-b", new RestDriver(Connection.fixture(eastB)));
        }

        void ratios(long first, long second) {
            assert eastA.ratio(POOL, MEMBER).orElseThrow() == first : eastA.ratio(POOL, MEMBER);
            assert eastB.ratio(POOL, MEMBER).orElseThrow() == second : eastB.ratio(POOL, MEMBER);
        }

        @Override public void close() throws IOException {
            eastA.close();
            eastB.close();
            try (var paths = Files.walk(journal)) {
                for (var path : paths.sorted(Comparator.reverseOrder()).toList()) Files.delete(path);
            }
        }
    }
}

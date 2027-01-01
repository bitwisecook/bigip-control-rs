// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.WorkloadAssociations.*;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.transport.Connection;
import java.io.IOException;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.concurrent.atomic.AtomicInteger;

public class WorkloadAssociationsTest {
    private static BigipException refused(String code, Runnable operation) {
        try {
            operation.run();
            throw new AssertionError("Expected " + code);
        } catch (BigipException failure) {
            assert failure.code().equals(code) : failure;
            return failure;
        }
    }

    public static void main(String[] args) throws Exception {
        var requests = new AtomicInteger();
        var driver = new RestDriver(Connection.exchange(request -> {
            requests.incrementAndGet();
            throw new AssertionError("Association lookup accessed the device");
        }));
        var drivers = Map.of("east", List.of(driver), "west", List.of(driver));
        var workload = new WorkloadId("registry", "café 🚀 checkout");
        var key = new Key("ltm/pool", "/Tenant/pool").part("ltm/pool/members", "/Tenant/a:443");
        var object = new ObjectId("east", key);
        var foreign = new ObjectId("outside", key);
        var exact = new Match(workload, object);
        var candidate = new Match(workload, new ObjectId("west", key), Optional.of("two owners"));
        var source = new Source("registry", Optional.of("r7"), List.of(exact, candidate), Optional.empty());
        var partial = new Source("discovery", Optional.empty(), List.of(), Optional.of("offline"));
        var reverse = new Source("registry", Optional.of("r7"), List.of(exact), Optional.empty());

        Report copied;
        try (var adaptor = Adaptor.open(drivers); var estate = adaptor.estate()) {
            var report = estate.workloadAssociations(workload, selected -> {
                assert selected.equals(workload);
                assert Thread.currentThread().isVirtual();
                assert estate.workloadAssociations(selected, lookup -> List.of()).sources().isEmpty();
                return List.of(source, partial);
            });
            assert report.lookup().equals(workload);
            assert report.sources().size() == 2 && report.sources().containsAll(List.of(source, partial));
            copied = estate.workloadAssociations(object, selected -> {
                assert selected.equals(object);
                return List.of(reverse);
            });
            refused("bigip.adaptor.authority", () -> estate.workloadAssociations(foreign, selected -> {
                throw new AssertionError("Foreign lookup reached resolver");
            }));
            refused("bigip.observation.invalid", () -> estate.workloadAssociations(object,
                selected -> List.of(source)));
            refused("bigip.observation.invalid", () -> estate.workloadAssociations(workload,
                selected -> List.of(source, source)));
            refused("bigip.adaptor.authority", () -> estate.workloadAssociations(workload,
                selected -> List.of(new Source("registry", Optional.of("r7"),
                    List.of(new Match(workload, foreign)), Optional.empty()))));
            var cause = new IOException("private resolver message");
            var failure = refused("bigip.observation.invalid", () -> estate.workloadAssociations(workload,
                selected -> { throw cause; }));
            assert failure.getCause() == cause && !failure.getMessage().contains(cause.getMessage());
        }
        assert copied.lookup().equals(object) && copied.sources().equals(List.of(reverse));
        assert ((ObjectId) copied.lookup()).key().parent().equals(key.parent());

        try (var adaptor = AsyncAdaptor.open(drivers); var estate = adaptor.estate()) {
            var entered = new CountDownLatch(1);
            var cancelled = new CountDownLatch(1);
            var pending = new CompletableFuture<List<Source>>();
            pending.whenComplete((value, error) -> { if (pending.isCancelled()) cancelled.countDown(); });
            var lookup = estate.workloadAssociations(object, selected -> {
                assert selected.equals(object);
                entered.countDown();
                return pending;
            });
            assert entered.await(5, TimeUnit.SECONDS);
            assert lookup.cancel(false) && lookup.isCancelled();
            assert cancelled.await(5, TimeUnit.SECONDS);
            assert !pending.complete(List.of(reverse));

            var timeoutEntered = new CountDownLatch(1);
            var timeoutPending = new CompletableFuture<List<Source>>();
            var timed = estate.workloadAssociations(object, selected -> {
                timeoutEntered.countDown();
                return timeoutPending;
            });
            assert timeoutEntered.await(5, TimeUnit.SECONDS);
            timed.orTimeout(20, TimeUnit.MILLISECONDS);
            try {
                timed.join();
                throw new AssertionError("Received a timed-out report");
            } catch (java.util.concurrent.CompletionException failure) {
                assert failure.getCause() instanceof TimeoutException : failure;
            }
            try {
                timeoutPending.get(5, TimeUnit.SECONDS);
                throw new AssertionError("Timeout did not cancel its resolver future");
            } catch (CancellationException expected) {
                assert timeoutPending.isCancelled();
            }

            var retained = estate.workloadAssociations(object, selected -> {
                estate.close();
                return CompletableFuture.completedFuture(List.of(reverse));
            });
            assert retained.get(5, TimeUnit.SECONDS).sources().equals(List.of(reverse));
        }
        try (var adaptor = Adaptor.open(drivers); var estate = adaptor.estate()) {
            var entered = new CountDownLatch(1);
            var interrupted = new CountDownLatch(1);
            var waiter = new FutureTask<Void>(() -> {
                try {
                    estate.workloadAssociations(workload, selected -> {
                        entered.countDown();
                        try {
                            Thread.sleep(5000);
                        } catch (InterruptedException stopped) {
                            interrupted.countDown();
                            throw stopped;
                        }
                        throw new AssertionError("Blocking provider did not stop");
                    });
                    throw new AssertionError("Blocking lookup did not stop");
                } catch (CancellationException stopped) {
                    assert Thread.currentThread().isInterrupted();
                }
                return null;
            });
            var thread = Thread.ofVirtual().start(waiter);
            assert entered.await(5, TimeUnit.SECONDS);
            thread.interrupt();
            waiter.get(10, TimeUnit.SECONDS);
            assert interrupted.await(5, TimeUnit.SECONDS);
        }
        assert requests.get() == 0;
        System.out.println("Java workload associations: ok");
    }
}

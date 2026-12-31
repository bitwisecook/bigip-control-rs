// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor;
import io.github.bitwisecook.bigip.adaptor.DeviceIdentity;
import io.github.bitwisecook.bigip.adaptor.EncryptedUcsRequest;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class EncryptedUcsTest {
    public static final byte[] PAYLOAD = "\u008cverified archive body tail".getBytes(StandardCharsets.ISO_8859_1);
    public static final EncryptedUcsRequest REQUEST = new EncryptedUcsRequest(
        "machineId:edge", new DeviceIdentity("21.1.0.4", "0.0.3"), "reviewed.ucs", 27,
        "eeabad3075bbd3baa0bfbc6dcba564f18bcb41a8d4bbdcb06118ec0d3d74d9c8");

    public static final class Fixture implements Exchange {
        final boolean changed;
        volatile int parts;

        public Fixture(boolean changed) { this.changed = changed; }

        public Map<String, RestDriver> drivers() {
            return Map.of("edge", new RestDriver(Connection.exchange(this).withAccount("ucs-reader")));
        }

        public int parts() { return parts; }

        @Override public boolean verifiesTls() { return true; }

        @Override public RestResponse send(RestRequest request) {
            assert request.method().equals("GET");
            return switch (request.target()) {
                case "/mgmt/tm/auth/user/ucs-reader" -> json("""
                    {"partitionAccess":[{"name":"all-partitions","role":"admin"}]}
                    """);
                case "/mgmt/tm/sys/version" -> json("""
                    {"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}}}}}}
                    """);
                case "/mgmt/tm/cm/device" -> json("""
                    {"items":[{"selfDevice":true,"machineId":"edge"}]}
                    """);
                case "/mgmt/shared/file-transfer/ucs-downloads/reviewed.ucs" -> download(request);
                default -> throw new AssertionError(request.target());
            };
        }

        private RestResponse download(RestRequest request) {
            var range = request.headers().entrySet().stream()
                .filter(row -> row.getKey().equalsIgnoreCase("content-range")).findFirst().orElseThrow().getValue();
            if (++parts == 1) {
                assert range.equals(List.of("0-26/0"));
                return RestResponse.of(200, Map.of("Content-Range", List.of("0-21/27")),
                    Arrays.copyOf(PAYLOAD, 22));
            }
            assert parts == 2 && range.equals(List.of("22-26/0"));
            byte[] tail = changed ? " fail".getBytes(StandardCharsets.US_ASCII) : Arrays.copyOfRange(PAYLOAD, 22, 27);
            return RestResponse.of(200, Map.of("Content-Range", List.of("22-26/27")), tail);
        }

        private static RestResponse json(String body) {
            return RestResponse.of(200, Map.of(), body.getBytes(StandardCharsets.UTF_8));
        }
    }

    private static void completedTransfer() throws Exception {
        var fixture = new Fixture(false);
        try (var adaptor = Adaptor.open(fixture.drivers())) {
            var staging = new ByteArrayOutputStream();
            var device = adaptor.device("edge");
            try {
                device.downloadEncryptedUcs(REQUEST, 26, staging, Duration.ofSeconds(5));
                throw new AssertionError("accepted a byte limit below the reviewed size");
            } catch (BigipException expected) {
                assert expected.code().equals("bigip.file.limit") : expected;
                assert fixture.parts() == 0 && staging.size() == 0;
            }
            var receipt = device.downloadEncryptedUcs(REQUEST, 27, staging, Duration.ofSeconds(5));
            assert Arrays.equals(staging.toByteArray(), PAYLOAD);
            assert receipt.member().equals(REQUEST.member()) && receipt.software().equals(REQUEST.software());
            assert receipt.sha256().equals(REQUEST.sha256()) && receipt.size() == 27 && fixture.parts() == 2;
        }
    }

    private static void refusedDigestAndStaging() throws Exception {
        var changed = new Fixture(true);
        try (var adaptor = Adaptor.open(changed.drivers())) {
            try {
                adaptor.device("edge").downloadEncryptedUcs(REQUEST, 27, new ByteArrayOutputStream(), Duration.ZERO);
                throw new AssertionError("accepted an unexpected digest");
            } catch (BigipException expected) {
                assert expected.code().equals("bigip.file.digest") : expected;
            }
        }
        for (boolean flush : new boolean[]{false, true}) {
            var fixture = new Fixture(false);
            var refusal = new IOException("staging failure");
            try (var adaptor = Adaptor.open(fixture.drivers())) {
                var staging = new OutputStream() {
                    @Override public void write(int value) throws IOException {
                        if (!flush) throw refusal;
                    }
                    @Override public void flush() throws IOException {
                        if (flush) throw refusal;
                    }
                };
                try {
                    adaptor.device("edge").downloadEncryptedUcs(REQUEST, 27, staging, Duration.ZERO);
                    throw new AssertionError("accepted a failed staging output");
                } catch (IOException expected) {
                    assert expected == refusal;
                    assert fixture.parts() == (flush ? 2 : 1);
                }
            }
        }
    }

    private static void cancelledTransferKeepsStagingUntilTheWriterReturns() throws Exception {
        var fixture = new Fixture(false);
        var started = new CountDownLatch(1);
        var release = new CountDownLatch(1);
        var staging = new OutputStream() {
            @Override public void write(int value) { throw new AssertionError("expected a chunk"); }
            @Override public void write(byte[] chunk) {
                started.countDown();
                try {
                    assert release.await(5, TimeUnit.SECONDS);
                } catch (InterruptedException stopped) {
                    throw new AssertionError(stopped);
                }
            }
            @Override public void flush() { throw new AssertionError("cancelled output flushed"); }
        };
        try (var adaptor = AsyncAdaptor.open(fixture.drivers())) {
            var transfer = adaptor.device("edge").downloadEncryptedUcs(REQUEST, 27, staging, Duration.ZERO);
            var result = transfer.completion().toCompletableFuture();
            try {
                assert started.await(5, TimeUnit.SECONDS);
                transfer.requestCancellation();
                assert !result.isDone();
            } finally {
                release.countDown();
            }
            try {
                result.get(5, TimeUnit.SECONDS);
                throw new AssertionError("cancelled transfer returned a receipt");
            } catch (ExecutionException stopped) {
                assert stopped.getCause() instanceof CancellationException : stopped;
                assert stopped.getCause().getMessage().startsWith("bigip.wait.cancelled:") : stopped;
                assert fixture.parts() == 1;
            }
        }
    }

    public static void main(String[] args) throws Exception {
        completedTransfer();
        refusedDigestAndStaging();
        cancelledTransferKeepsStagingUntilTheWriterReturns();
        System.out.println("Java encrypted UCS: verified staging, digest and sink refusals, cancellation");
    }
}

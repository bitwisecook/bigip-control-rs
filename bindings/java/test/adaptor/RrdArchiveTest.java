// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor;
import io.github.bitwisecook.bigip.adaptor.RrdArchive;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.driver.RrdDataset;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.transport.Connection;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.HexFormat;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

public class RrdArchiveTest {
    private static final byte[] IMAGE = "RRD\0".concat("0003\0fixture data").getBytes(StandardCharsets.US_ASCII);
    private static final RrdArchive.Origin ORIGIN = new RrdArchive.Origin("east", "mémber", "21.1.0", "0.0.4", "boot-a");
    private static final RrdArchive.Request REQUEST = new RrdArchive.Request(RrdDataset.CPU, IMAGE.length);

    private static RrdArchive.Receipt evidence(byte[] image) throws Exception {
        return new RrdArchive.Receipt(ORIGIN, REQUEST.dataset(), RrdArchive.Consistency.COORDINATED_READ,
            image.length, HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(image)));
    }

    private static class Fixture implements RrdArchive.Provider {
        byte[] image = IMAGE;
        RrdArchive.Origin last = ORIGIN;
        RrdArchive.Receipt receipt;
        InputStream input;
        IOException closeError;
        int reads, opens, receipts, closes, finalLimit;
        CountDownLatch closed = new CountDownLatch(1);
        Fixture() throws Exception { receipt = evidence(IMAGE); }

        @Override public RrdArchive.Origin origin() { return reads++ == 0 ? ORIGIN : last; }

        @Override public RrdArchive.Snapshot open(RrdArchive.Origin expected, RrdArchive.Request request) {
            opens++;
            assert expected.equals(ORIGIN) && request.equals(REQUEST);
            var stream = input != null ? input : new ByteArrayInputStream(image) {
                @Override public int read(byte[] bytes, int off, int len) {
                    finalLimit = len;
                    return super.read(bytes, off, Math.min(len, 7));
                }
            };
            return new RrdArchive.Snapshot() {
                @Override public InputStream stream() { return stream; }
                @Override public RrdArchive.Receipt receipt() { receipts++; return receipt; }
                @Override public void close() throws IOException {
                    closes++;
                    try { stream.close(); } finally { closed.countDown(); }
                    if (closeError != null) throw closeError;
                }
            };
        }
    }

    static Map<String, List<RestDriver>> drivers() {
        return Map.of("east", List.of(new RestDriver(Connection.exchange(request -> {
            throw new AssertionError("Raw RRD accessed the driver");
        }))));
    }

    public static void main(String[] args) throws Exception {
        var fixture = new Fixture();
        RrdArchive result;
        try (var adaptor = Adaptor.open(drivers())) {
            var device = adaptor.device("east");
            result = device.rrdArchive(ORIGIN, REQUEST, fixture);

            var wrongAuthority = new Fixture();
            refused("bigip.device.identity-changed", () -> device.rrdArchive(
                new RrdArchive.Origin("west", ORIGIN.member(), ORIGIN.version(), ORIGIN.build(), ORIGIN.bootId()),
                REQUEST, wrongAuthority));
            assert wrongAuthority.reads == 0 && wrongAuthority.opens == 0;

            var rebooted = new Fixture();
            rebooted.last = new RrdArchive.Origin("east", ORIGIN.member(), ORIGIN.version(), ORIGIN.build(), "boot-b");
            refused("bigip.device.identity-changed", () -> device.rrdArchive(ORIGIN, REQUEST, rebooted));
            assert rebooted.closes == 1 && rebooted.reads == 2;

            var oversized = new Fixture();
            oversized.image = Arrays.copyOf(IMAGE, IMAGE.length + 1);
            refused("bigip.rrd.archive-size", () -> device.rrdArchive(ORIGIN, REQUEST, oversized));
            assert oversized.closes == 1 && oversized.receipts == 0 && oversized.finalLimit == 1;

            var corrupt = new Fixture();
            corrupt.image = IMAGE.clone();
            corrupt.image[0] = 0;
            corrupt.receipt = evidence(corrupt.image);
            refused("bigip.rrd.archive-receipt", () -> device.rrdArchive(ORIGIN, REQUEST, corrupt));
            assert corrupt.closes == 1 && corrupt.receipts == 1;

            var broken = new Fixture();
            var cause = new IOException("private provider details");
            broken.closeError = cause;
            var failure = refused("bigip.rrd.archive-provider", () -> device.rrdArchive(ORIGIN, REQUEST, broken));
            assert failure.getCause() == cause && !failure.getMessage().contains(cause.getMessage());
            assert broken.closes == 1 && broken.reads == 1;
        }
        assert result.receipt().equals(evidence(IMAGE));
        assert result.bytes().isReadOnly();
        var copy = new byte[result.bytes().remaining()];
        result.bytes().get(copy);
        assert Arrays.equals(copy, IMAGE) && result.bytes().position() == 0;
        assert fixture.reads == 2 && fixture.opens == 1 && fixture.receipts == 1 && fixture.closes == 1;
        assert fixture.finalLimit == 1;

        var stalled = new Fixture();
        var entered = new CountDownLatch(1);
        var release = new CountDownLatch(1);
        stalled.input = new ByteArrayInputStream(IMAGE) {
            @Override public int read(byte[] bytes, int off, int len) {
                entered.countDown();
                try {
                    if (!release.await(5, TimeUnit.SECONDS)) throw new AssertionError("no release");
                } catch (InterruptedException stopped) {
                    throw new AssertionError(stopped);
                }
                return super.read(bytes, off, len);
            }
        };
        try (var adaptor = AsyncAdaptor.open(drivers())) {
            var pending = adaptor.device("east").rrdArchive(ORIGIN, REQUEST, stalled);
            try {
                assert entered.await(5, TimeUnit.SECONDS);
                assert pending.cancel(false) && pending.isCancelled();
            } finally {
                release.countDown();
            }
            assert stalled.closed.await(5, TimeUnit.SECONDS);
            assert stalled.closes == 1 && stalled.receipts == 0 && stalled.reads == 1;
        }
        System.out.println("Java raw RRD: ok");
    }

    private static BigipException refused(String code, Runnable operation) {
        try {
            operation.run();
            throw new AssertionError("Expected " + code);
        } catch (BigipException failure) {
            assert failure.code().equals(code) : failure;
            return failure;
        }
    }
}

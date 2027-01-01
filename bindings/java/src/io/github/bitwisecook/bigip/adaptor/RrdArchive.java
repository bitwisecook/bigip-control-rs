// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.driver.RrdDataset;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.util.Objects;

/** An owned copy of one original round-robin database and its verified receipt. */
public final class RrdArchive {
    /**
     * Physical identity of one RRD source.
     * @param authority logical authority in the adaptor
     * @param member physical member
     * @param version software version
     * @param build software build
     * @param bootId boot identity
     */
    public record Origin(String authority, String member, String version, String build, String bootId) {
        byte[][] encode() {
            return new byte[][] {
                NativeText.encode(authority, "authority"), NativeText.encode(member, "member"),
                NativeText.encode(version, "version"), NativeText.encode(build, "build"),
                NativeText.encode(bootId, "bootId")
            };
        }

        static Origin decode(byte[][] fields) {
            return new Origin(NativeText.decode(fields[0]), NativeText.decode(fields[1]),
                NativeText.decode(fields[2]), NativeText.decode(fields[3]), NativeText.decode(fields[4]));
        }
    }

    /** Evidence for how the provider obtained a stable image. */
    public enum Consistency {
        /** A verified immutable snapshot. */
        IMMUTABLE_SNAPSHOT(1),
        /** A read coordinated with the writer. */
        COORDINATED_READ(2);

        private final int code;
        Consistency(int code) { this.code = code; }
        static Consistency decode(long code) {
            return switch ((int) code) {
                case 1 -> IMMUTABLE_SNAPSHOT;
                case 2 -> COORDINATED_READ;
                default -> throw new IllegalStateException("Unknown native RRD consistency");
            };
        }
    }

    /**
     * Bounded snapshot request.
     * @param dataset fixed RRD dataset
     * @param maxBytes largest permitted image in bytes
     */
    public record Request(RrdDataset dataset, int maxBytes) {
        /** Validates the dataset and byte limit. */
        public Request {
            Objects.requireNonNull(dataset, "dataset");
            if (maxBytes <= 0) throw new IllegalArgumentException("The RRD byte limit must be positive");
        }
    }

    /**
     * Evidence that accompanies an image.
     * @param origin physical source
     * @param dataset fixed RRD dataset
     * @param consistency verified acquisition method
     * @param length original file length
     * @param sha256 hexadecimal SHA-256 of the original bytes
     */
    public record Receipt(Origin origin, RrdDataset dataset, Consistency consistency, long length, String sha256) {}

    /** A stable snapshot opened by the provider. The SDK closes it exactly once. */
    public interface Snapshot extends AutoCloseable {
        /**
         * Returns the stream for this snapshot. Reads must respect the requested buffer length.
         * @return the stream
         * @throws IOException if the stream cannot be obtained
         */
        InputStream stream() throws IOException;

        /**
         * Returns the evidence after the stream reaches EOF.
         * @return final receipt
         * @throws IOException if evidence cannot be obtained
         */
        Receipt receipt() throws IOException;

        /** Releases the snapshot, including its stream. */
        @Override void close() throws IOException;
    }

    /** A caller-qualified provider bound to the same authenticated physical appliance. */
    public interface Provider {
        /**
         * Reads fresh physical identity before or after a copy.
         * @return source identity
         * @throws IOException if identity cannot be read
         */
        Origin origin() throws IOException;

        /**
         * Opens a verified stable snapshot. Use finite deadlines for all provider I/O.
         * @param expected required physical source
         * @param request fixed dataset and byte limit
         * @return the snapshot
         * @throws IOException if the snapshot cannot be opened
         */
        Snapshot open(Origin expected, Request request) throws IOException;
    }

    private final Receipt receipt;
    private final ByteBuffer buffer;

    RrdArchive(Object[] result) {
        receipt = new Receipt(Origin.decode((byte[][]) result[0]), dataset((Long) result[1]),
            Consistency.decode((Long) result[2]), (Long) result[3], NativeText.decode((byte[]) result[4]));
        buffer = ByteBuffer.wrap((byte[]) result[5]).asReadOnlyBuffer();
    }

    /**
     * Describes the verified image.
     * @return the receipt
     */
    public Receipt receipt() { return receipt; }

    /**
     * Gives a fresh read-only view over the owned original bytes.
     * @return a buffer positioned at the start of the image
     */
    public ByteBuffer bytes() { return buffer.asReadOnlyBuffer(); }

    static int datasetCode(RrdDataset dataset) {
        return switch (dataset) {
            case CPU -> 0;
            case MEMORY -> 1;
            case THROUGHPUT -> 2;
            case CONNECTIONS -> 3;
        };
    }

    private static RrdDataset dataset(long code) {
        return switch ((int) code) {
            case 0 -> RrdDataset.CPU;
            case 1 -> RrdDataset.MEMORY;
            case 2 -> RrdDataset.THROUGHPUT;
            case 3 -> RrdDataset.CONNECTIONS;
            default -> throw new IllegalStateException("Unknown native RRD dataset");
        };
    }

    // Only JNI calls this bridge. Native callback handles are confined to its stack.
    static final class Bridge {
        private final Provider provider;
        private final Request request;
        private Exception failure;

        Bridge(Provider provider, Request request) {
            this.provider = Objects.requireNonNull(provider, "provider");
            this.request = Objects.requireNonNull(request, "request");
        }

        byte[][] origin() {
            try {
                return provider.origin().encode();
            } catch (Exception refused) {
                failure = refused;
                return null;
            }
        }

        RuntimeException withCause(RuntimeException error) {
            if (failure != null) {
                try {
                    error.initCause(failure);
                } catch (IllegalStateException alreadySet) {
                    error.addSuppressed(failure);
                }
            }
            return error;
        }

        boolean copy(byte[][] expected, long transfer) {
            try (var snapshot = provider.open(Origin.decode(expected), request)) {
                if (!Native.rrdTransferActive(transfer)) return false;
                var stream = snapshot.stream();
                var bytes = new byte[Math.min(request.maxBytes(), 64 * 1024)];
                int remaining = request.maxBytes();
                while (Native.rrdTransferActive(transfer)) {
                    int limit = (int) Math.min(bytes.length, (long) remaining + 1);
                    int count = stream.read(bytes, 0, limit);
                    if (count == -1) {
                        var receipt = snapshot.receipt();
                        return Native.rrdTransferFinish(transfer, receipt.origin().encode(),
                            datasetCode(receipt.dataset()), receipt.consistency().code,
                            receipt.length(), NativeText.encode(receipt.sha256(), "sha256"));
                    }
                    if (count <= 0 || count > limit || !Native.rrdTransferWrite(transfer, bytes, count)) {
                        return false;
                    }
                    remaining -= count;
                }
                return false;
            } catch (Exception refused) {
                failure = refused;
                return false;
            }
        }
    }
}

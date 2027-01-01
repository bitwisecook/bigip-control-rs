// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import io.github.bitwisecook.bigip.NativeText;
import java.lang.ref.Cleaner;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.Optional;

/** An in-process reader for one provisioned, newline-framed BIG-IP log. */
public final class LogReader implements AutoCloseable {
    private static final int MAX_CHUNK_BYTES = 16 * 1024;

    /** The native file selected by the host. */
    public enum Source {
        /** The audit log. */ AUDIT(1),
        /** The LTM log. */ LTM(2);

        private final int code;
        Source(int code) { this.code = code; }
    }

    /**
     * The verified origin of the native file that the host follows.
     * @param source the native file
     * @param authority configuration authority
     * @param member verified physical member
     * @param version BIG-IP software version
     * @param build BIG-IP software build
     */
    public record Origin(Source source, String authority, String member, String version, String build) {}

    /** A configuration, monitor, session, or continuity signal. */
    public enum Kind {
        /** An object was created. */ CREATED(1),
        /** An object was modified. */ MODIFIED(2),
        /** An object was deleted. */ DELETED(3),
        /** An object was renamed. */ RENAMED(4),
        /** The monitor reports up. */ MONITOR_UP(5),
        /** The monitor reports down. */ MONITOR_DOWN(6),
        /** The monitor is checking. */ MONITOR_CHECKING(7),
        /** An unrecognized monitor state. */ MONITOR_UNKNOWN(8),
        /** The session is enabled. */ SESSION_ENABLED(9),
        /** The session is disabled. */ SESSION_DISABLED(10),
        /** An unrecognized session state. */ SESSION_UNKNOWN(11),
        /** The stream lost continuity. */ INTERRUPTED(12),
        /** The reader discarded an oversized frame. */ OVERSIZE_FRAME(13);

        private static final Kind[] KINDS = values();
        private final int code;
        Kind(int code) { this.code = code; }

        private static Kind from(long code) {
            for (Kind kind : KINDS) {
                if (kind.code == code) return kind;
            }
            throw new IllegalStateException("Unknown native log evidence kind " + code);
        }
    }

    /**
     * A hint or gap copied from the native reader.
     * @param kind observed signal
     * @param code native message code, empty for gaps
     * @param pool qualified pool scope, when proved
     * @param member native pool member identifier, when reported
     */
    public record Evidence(Kind kind, Optional<String> code, Optional<String> pool, Optional<String> member) {
        private static Evidence copy(Object[] row) {
            return new Evidence(Kind.from(FromNative.number(row[0])),
                optionalText(row[1]), optionalText(row[2]), optionalText(row[3]));
        }

        private static Optional<String> optionalText(Object value) {
            return Optional.ofNullable(value).map(FromNative::text);
        }
    }

    /**
     * Owned evidence received from one provisioned source at a host timestamp.
     * @param origin verified source identity
     * @param receivedAt receipt time at millisecond precision
     * @param evidence immutable sequence of hints and gaps
     */
    public record Batch(Origin origin, Instant receivedAt, List<Evidence> evidence) {
        /** Copies the evidence list. */
        public Batch {
            evidence = List.copyOf(evidence);
        }
    }

    private final Origin origin;
    private final NativeMemory memory;
    private final Cleaner.Cleanable cleanable;

    /**
     * Opens a reader at a fresh record boundary. The caller supplies the log transport.
     * @param origin verified origin of the stream
     */
    public LogReader(Origin origin) {
        this.origin = Objects.requireNonNull(origin, "log origin");
        long pointer = Native.logOpen(Objects.requireNonNull(origin.source(), "log source").code,
            NativeText.encode(origin.authority(), "log authority"),
            NativeText.encode(origin.member(), "log member"),
            NativeText.encode(origin.version(), "log version"),
            NativeText.encode(origin.build(), "log build"));
        memory = new NativeMemory("log reader", pointer, Native::logFree);
        cleanable = NativeMemory.own(this, memory);
    }

    /**
     * Supplies a chunk and returns all complete hints. Send chunks in stream order.
     * @param bytes input of at most 16 KiB
     * @param receivedAt host receipt time
     * @return owned log evidence
     */
    public synchronized Batch push(byte[] bytes, Instant receivedAt) {
        if (Objects.requireNonNull(bytes, "log bytes").length > MAX_CHUNK_BYTES)
            throw new IllegalArgumentException("The log chunk exceeds 16 KiB");
        long millis = millis(receivedAt);
        return copy(millis, memory.use(pointer -> Native.logPush(pointer, bytes, millis)));
    }

    /**
     * Discards a partial record and returns a gap. Resume at a fresh record boundary.
     * @param receivedAt host receipt time of the interruption
     * @return an owned batch with one gap
     */
    public synchronized Batch interrupted(Instant receivedAt) {
        long millis = millis(receivedAt);
        return copy(millis, memory.use(pointer -> Native.logInterrupted(pointer, millis)));
    }

    /** Releases the native reader. Earlier batches remain usable. */
    @Override public synchronized void close() {
        cleanable.clean();
    }

    private Batch copy(long millis, Object[] rows) {
        var evidence = new ArrayList<Evidence>(rows.length);
        for (var row : rows) evidence.add(Evidence.copy((Object[]) row));
        return new Batch(origin, Instant.ofEpochMilli(millis), evidence);
    }

    private static long millis(Instant time) {
        if (Objects.requireNonNull(time, "log receipt time").isBefore(Instant.EPOCH))
            throw new IllegalArgumentException("Log receipt time precedes the Unix epoch");
        try {
            return time.toEpochMilli();
        } catch (ArithmeticException error) {
            throw new IllegalArgumentException("Log receipt time exceeds the Unix millisecond range", error);
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;
import java.lang.ref.Cleaner;
import java.math.BigInteger;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.NoSuchElementException;
import java.util.Objects;
import java.util.Optional;
import java.util.function.LongConsumer;

/** A read-only BIG-IP snapshot indexed in-process. Use try-with-resources to release it. */
public final class Archive implements AutoCloseable, Estate.Reader {
    static final Cleaner CLEANER = Cleaner.create();
    private final Handle handle;
    private final Cleaner.Cleanable cleanable;

    Handle estateHandle() { return handle; }

    /** Supported saved configuration formats. */
    public enum Format {
        /** Saved text configuration. */ SCF(1),
        /** User configuration set. */ UCS(2),
        /** Diagnostic snapshot. */ QKVIEW(3);

        private final int code;
        Format(int code) { this.code = code; }
    }

    /** Managed object kinds used by read drivers. */
    public enum Kind {
        /** LTM virtual server. */ VIRTUAL_SERVER(1),
        /** LTM pool. */ POOL(2),
        /** LTM monitor. */ MONITOR(3),
        /** iRule. */ RULE(4),
        /** BIG-IP DNS pool. */ DNS_POOL(5),
        /** BIG-IP DNS Wide IP. */ WIDE_IP(6);

        final int code;
        Kind(int code) { this.code = code; }
    }

    /** A native managed field value. */
    public sealed interface Value permits Text, Unsigned, Elements, Fields, NullValue {
        /**
         * Get this value as text.
         * @return UTF-8 text decoded as a Java string
         */
        default String text() { return ((Text) this).value(); }

        /**
         * Get this value as an unsigned integer.
         * @return the integer
         */
        default BigInteger number() { return ((Unsigned) this).value(); }

        /**
         * Get this value as a list.
         * @return the immutable list
         */
        default List<Value> elements() { return ((Elements) this).values(); }

        /**
         * Get this value as an object.
         * @return the native object fields
         */
        default Fields object() { return (Fields) this; }
    }

    /**
     * A text field.
     * @param value decoded text
     */
    public record Text(String value) implements Value {}

    /**
     * An unsigned 64-bit field.
     * @param value unsigned integer without precision loss
     */
    public record Unsigned(BigInteger value) implements Value {}

    /**
     * A list-valued field.
     * @param values ordered values
     */
    public record Elements(List<Value> values) implements Value {
        /**
         * Make an immutable list value.
         * @param values ordered values
         */
        public Elements { values = List.copyOf(values); }
    }

    /**
     * An object-valued field.
     * @param values named fields in lexical order
     */
    public record Fields(Map<String, Value> values) implements Value {
        /**
         * Make an immutable object value.
         * @param values named fields
         */
        public Fields { values = Collections.unmodifiableMap(new LinkedHashMap<>(values)); }

        /**
         * Read a named field.
         * @param name field name
         * @return the field value
         * @throws NoSuchElementException if the field is unavailable
         */
        public Value field(String name) {
            var result = values.get(name);
            if (result == null) throw new NoSuchElementException(name);
            return result;
        }
    }

    /** A confirmed null field. */
    public enum NullValue implements Value {
        /** The null value. */ INSTANCE
    }

    /**
     * A projection and its snapshot revision. An unknown observation has neither.
     * @param value projected fields, if known
     * @param revision snapshot revision, if the value is known
     */
    public record Observation(Optional<Fields> value, Optional<String> revision) {}

    private Archive(long pointer) {
        this.handle = new Handle(pointer, Native::free);
        this.cleanable = CLEANER.register(this, handle);
    }

    /**
     * Open a read-only archive using the bundled native library. Extract the SDK
     * and run the complete example below after saving it as {@code BigipArchive.java}.
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipArchive.java scf /path/to/archive-objects.scf
     * }</pre>
     *
     * {@snippet file="BigipArchive.java"}
     *
     * @param path snapshot path
     * @param format explicit snapshot format
     * @return indexed read-only snapshot
     * @throws IOException if the archive cannot be read
     */
    public static Archive open(Path path, Format format) throws IOException {
        return open(path, format, Optional.empty());
    }

    /**
     * Open a snapshot with an optional UCS passphrase.
     * @param path snapshot path
     * @param format explicit snapshot format
     * @param passphrase UCS passphrase, if supplied
     * @return indexed read-only snapshot
     * @throws IOException if the archive cannot be read
     */
    public static Archive open(Path path, Format format, Optional<String> passphrase) throws IOException {
        byte[] password = passphrase.map(value -> NativeText.encode(value, "passphrase")).orElse(null);
        try {
            long pointer = Native.open(NativeText.encode(path.toString(), "archive path"), format.code, password);
            try {
                return new Archive(pointer);
            } catch (RuntimeException | Error failure) {
                Native.free(pointer);
                throw failure;
            }
        } finally {
            if (password != null) Arrays.fill(password, (byte) 0);
        }
    }

    /**
     * Read selected managed fields of a qualified object. Observations own
     * their Java values and remain usable after the archive closes.
     * @param kind object kind
     * @param name partition-qualified object path
     * @param fields managed field names
     * @return observed fields and revision, or an unknown observation
     * @throws IOException if the native read fails
     * @throws IllegalStateException if the archive has been closed
     */
    public Observation observe(Kind kind, String name, String... fields) throws IOException {
        Objects.requireNonNull(kind, "kind");
        var selected = selectFields(fields);
        synchronized (handle) {
            if (handle.pointer == 0) throw new IllegalStateException("Archive is closed");
            long read = Native.read(handle.pointer, kind.code, NativeText.encode(name, "object path"), selected);
            try {
                return new Observation(readFields(read), readRevision(read));
            } finally {
                Native.freeRead(read);
            }
        }
    }

    /** Release the indexed snapshot. Repeated calls are safe. */
    @Override public void close() {
        handle.run();
        cleanable.clean();
    }

    static byte[][] selectFields(String[] fields) {
        var selected = new byte[fields.length][];
        for (int i = 0; i < fields.length; i++) {
            selected[i] = NativeText.encode(fields[i], "field name");
        }
        return selected;
    }

    static Optional<Fields> readFields(long read) throws IOException {
        long value = Native.value(read);
        return value == 0 ? Optional.empty() : Optional.of(decode(value).object());
    }

    static Optional<String> readRevision(long read) {
        byte[] revision = Native.revision(read);
        return revision == null ? Optional.empty() : Optional.of(NativeText.decode(revision));
    }

    private static Value decode(long value) throws IOException {
        return switch (Native.kind(value)) {
            case 1 -> NullValue.INSTANCE;
            case 2 -> new Text(NativeText.decode(Native.text(value)));
            case 3 -> new Unsigned(new BigInteger(Long.toUnsignedString(Native.unsigned(value))));
            case 4 -> {
                int size = Math.toIntExact(Native.size(value));
                var items = new ArrayList<Value>(size);
                for (int index = 0; index < size; index++) items.add(decode(Native.at(value, index)));
                yield new Elements(items);
            }
            case 5 -> {
                int size = Math.toIntExact(Native.size(value));
                var fields = new LinkedHashMap<String, Value>(size);
                for (int index = 0; index < size; index++) {
                    var name = NativeText.decode(Native.fieldName(value, index));
                    fields.put(name, decode(Native.fieldAt(value, index)));
                }
                yield new Fields(fields);
            }
            default -> throw new IOException("Unexpected native managed value type");
        };
    }

    static final class Handle implements Runnable {
        private final LongConsumer release;
        long pointer;
        private long deferred;
        private int borrowers;

        Handle(long pointer, LongConsumer release) {
            this.pointer = pointer;
            this.release = release;
        }

        synchronized long borrow() {
            if (pointer == 0) throw new IllegalStateException("Estate reader is closed");
            borrowers++;
            return pointer;
        }

        synchronized void returnBorrow() {
            borrowers--;
            if (borrowers == 0 && deferred != 0) {
                release.accept(deferred);
                deferred = 0;
            }
        }

        @Override public synchronized void run() {
            if (pointer == 0) return;
            if (borrowers == 0) release.accept(pointer);
            else deferred = pointer;
            pointer = 0;
        }
    }

    static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native long open(byte[] path, int format, byte[] passphrase) throws IOException;
        private static native void free(long archive);
        private static native long read(long archive, int kind, byte[] name, byte[][] fields) throws IOException;
        static native long openSsh(byte[] host, byte[] username, byte[] password, byte[] knownHosts, int port)
            throws IOException;
        static native long openRest(byte[] host, byte[] username, byte[] password, int port, boolean verifyTls)
            throws IOException;
        static native long openTmshOverRest(byte[] host, byte[] username, byte[] password, int port, boolean verifyTls)
            throws IOException;
        static native long inspectRest(long session, int method, byte[] route, byte[][] parameters, byte[][] query)
            throws IOException;
        static native byte[] restRequestTarget(byte[] route, byte[][] parameters, byte[][] query) throws IOException;
        static native byte[][] restHeaders(long response);
        static native byte[] restBody(long response);
        static native int restStatus(long response);
        static native void freeRest(long response);
        static native void freeSession(long session);
        static native long readSession(long session, int kind, byte[] name, byte[][] fields) throws IOException;
        static native int state(long read);
        static native void freeRead(long read);
        private static native long value(long read);
        private static native byte[] revision(long read);
        private static native int kind(long value);
        private static native byte[] text(long value);
        private static native long unsigned(long value);
        private static native long size(long value);
        private static native long at(long value, int index);
        private static native byte[] fieldName(long value, int index);
        private static native long fieldAt(long value, int index);

        private static void fail(byte[] message) throws IOException {
            throw new IOException(message == null ? "BIG-IP read operation failed" : NativeText.decode(message));
        }
    }
}

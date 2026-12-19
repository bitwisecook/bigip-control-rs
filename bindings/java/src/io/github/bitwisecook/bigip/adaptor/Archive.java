// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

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
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.transport.NativeExchange;
import io.github.bitwisecook.bigip.transport.NativeHandle;

/**
 * Saved BIG-IP configuration that is ready for reads. It uses native memory, thus use
 * it in a try-with-resources statement.
 */
public final class Archive implements AutoCloseable, Estate.Reader {
    private final NativeHandle handle;
    private final Cleaner.Cleanable cleanable;

    NativeHandle estateHandle() { return handle; }

    /** Format of an archive. */
    public enum Format {
        /** Single configuration file. */ SCF(1),
        /** User configuration set archive. */ UCS(2),
        /** Diagnostic archive. */ QKVIEW(3);

        private final int code;
        Format(int code) { this.code = code; }
    }

    /**
     * Kind of an object that the library can read.
     *
     * @deprecated Give the kind as text in catalogue form, such as {@code "ltm/pool"}. This type
     *     goes in the next minor version.
     */
    @Deprecated(forRemoval = true)
    public enum Kind {
        /** LTM virtual server. */ VIRTUAL_SERVER("ltm/virtual"),
        /** LTM pool. */ POOL("ltm/pool"),
        /** LTM TCP monitor. */ MONITOR("ltm/monitor/tcp"),
        /** iRule. */ RULE("ltm/rule"),
        /** BIG-IP DNS pool of any record type. */ DNS_POOL("gtm/pool/*"),
        /** BIG-IP DNS wide IP of any record type. */ WIDE_IP("gtm/wideip/*");

        final String text;
        Kind(String text) { this.text = text; }
    }

    /**
     * Value of a managed field. The methods of this interface throw
     * {@link ClassCastException} if the value has another type.
     */
    public sealed interface Value permits Text, Unsigned, Elements, Fields, NullValue {
        /**
         * Reads a text value.
         * @return the text
         */
        default String text() { return ((Text) this).value(); }

        /**
         * Reads an unsigned integer.
         * @return the integer
         */
        default BigInteger number() { return ((Unsigned) this).value(); }

        /**
         * Reads a list.
         * @return the immutable list
         */
        default List<Value> elements() { return ((Elements) this).values(); }

        /**
         * Reads an object.
         * @return the fields
         */
        default Fields object() { return (Fields) this; }
    }

    /**
     * Text value.
     * @param value text
     */
    public record Text(String value) implements Value {}

    /**
     * Unsigned 64-bit value. A {@code BigInteger} holds it, because a {@code long} has
     * a sign.
     * @param value unsigned integer
     */
    public record Unsigned(BigInteger value) implements Value {}

    /**
     * List value.
     * @param values items, in order
     */
    public record Elements(List<Value> values) implements Value {
        /**
         * Keeps an immutable copy of the items.
         * @param values items, in order
         */
        public Elements { values = List.copyOf(values); }
    }

    /**
     * Object value.
     * @param values fields, in lexical order of their names
     */
    public record Fields(Map<String, Value> values) implements Value {
        /**
         * Keeps an immutable copy of the fields.
         * @param values fields, in the order to keep
         */
        public Fields { values = Collections.unmodifiableMap(new LinkedHashMap<>(values)); }

        /**
         * Returns one field.
         * @param name field name
         * @return the value
         * @throws NoSuchElementException if there is no such field
         */
        public Value field(String name) {
            var result = values.get(name);
            if (result == null) throw new NoSuchElementException(name);
            return result;
        }
    }

    /** Value of a field that the driver confirmed as empty. */
    public enum NullValue implements Value {
        /** The only instance. */ INSTANCE
    }

    /**
     * Result of one object read. The two parts are empty if the archive does not
     * establish all the fields.
     * @param value fields that were read
     * @param revision revision of the archive
     */
    public record Observation(Optional<Fields> value, Optional<String> revision) {}

    private Archive(long pointer) {
        this.handle = new NativeHandle(pointer, Native::free);
        this.cleanable = NativeHandle.CLEANER.register(this, handle);
    }

    /**
     * Opens an archive that has no passphrase.
     *
     * <p>Extract the SDK and save the example as {@code BigipArchive.java}, then run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipArchive.java scf /path/to/archive-objects.scf
     * }</pre>
     *
     * {@snippet file="adaptor/BigipArchive.java"}
     *
     * @param path path of the file
     * @param format format of the file
     * @return the open archive
     * @throws IOException if the file is not readable
     */
    public static Archive open(Path path, Format format) throws IOException {
        return open(path, format, Optional.empty());
    }

    /**
     * Opens an archive.
     * @param path path of the file
     * @param format format of the file
     * @param passphrase passphrase of an encrypted UCS
     * @return the open archive
     * @throws IOException if the file is not readable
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
     * Reads fields of one object. The observation stays valid after the archive closes.
     * @param kind object kind
     * @param name full path of the object
     * @param fields field names
     * @return the observation
     * @throws IOException if the read fails
     * @deprecated Give the kind as text, such as {@code "ltm/pool"}.
     */
    @Deprecated(forRemoval = true)
    @SuppressWarnings("removal")
    public Observation observe(Kind kind, String name, String... fields) throws IOException {
        return observe(Objects.requireNonNull(kind, "kind").text, name, fields);
    }

    /**
     * Reads fields of one object. The observation stays valid after the archive closes.
     * @param kind kind in catalogue form, such as {@code "ltm/pool"}
     * @param name full path of the object
     * @param fields field names
     * @return the observation, which is empty if the archive does not establish all the
     *     fields
     * @throws IOException if the read fails
     * @throws IllegalStateException if the archive is closed
     */
    public Observation observe(String kind, String name, String... fields) throws IOException {
        var kindText = NativeText.encode(Objects.requireNonNull(kind, "kind"), "object kind");
        var selected = selectFields(fields);
        synchronized (handle) {
            if (handle.pointer == 0) throw new IllegalStateException("Archive is closed");
            long read = Native.read(handle.pointer, kindText, NativeText.encode(name, "object path"), selected);
            try {
                return new Observation(readFields(read), readRevision(read));
            } finally {
                Native.freeRead(read);
            }
        }
    }

    /** Frees the native memory. A second call has no effect. */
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

    static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native long open(byte[] path, int format, byte[] passphrase) throws IOException;
        private static native void free(long archive);
        private static native long read(long archive, byte[] kind, byte[] name, byte[][] fields) throws IOException;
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
        static native long readSession(long session, byte[] kind, byte[] name, byte[][] fields) throws IOException;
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
            throw NativeExchange.explain(
                new IOException(message == null ? "BIG-IP read operation failed" : NativeText.decode(message)));
        }
    }
}

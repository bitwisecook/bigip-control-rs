// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalLong;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletionException;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Executor;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.RejectedExecutionException;
import java.util.function.LongConsumer;
import java.util.function.LongFunction;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.transport.Callbacks;

/** The native calls of the front door, and the waits in Java. */
final class Front {
    private Front() {}

    /** Frees the native memory of objects that nothing uses. */
    static final Cleaner CLEANER = Cleaner.create();

    /** Completes a future on the thread that does the native call, for the blocking API. */
    static final Executor DIRECT = Runnable::run;

    /**
     * Platform threads for the native calls. A virtual thread in a native call stays on its carrier,
     * so each wait is in Java and each native call is on one of these threads.
     */
    private static final ExecutorService WORKERS = Executors.newCachedThreadPool(
        Thread.ofPlatform().daemon(true).name("bigip-native-", 0).factory());

    /** Native memory that a call can borrow. A close during a call frees it after the call. */
    static final class Handle implements Runnable {
        private final String what;
        private final LongConsumer free;
        private long pointer;
        private int borrowers;
        private boolean closed;

        Handle(String what, long pointer, LongConsumer free) {
            if (pointer == 0) throw new IllegalStateException("The native library gave no " + what);
            this.what = what;
            this.pointer = pointer;
            this.free = free;
        }

        synchronized long borrow() {
            if (closed) throw new IllegalStateException("The " + what + " is closed");
            borrowers++;
            return pointer;
        }

        synchronized void giveBack() {
            if (--borrowers == 0 && closed) release();
        }

        <T> T use(LongFunction<T> work) {
            long borrowed = borrow();
            try {
                return work.apply(borrowed);
            } finally {
                giveBack();
            }
        }

        private void release() {
            if (pointer != 0) free.accept(pointer);
            pointer = 0;
        }

        @Override
        public synchronized void run() {
            if (closed) return;
            closed = true;
            if (borrowers == 0) release();
        }
    }

    /** Owns a native pointer, and frees it when its owner is closed or unreachable. */
    static Cleaner.Cleanable own(Object owner, Handle handle) { return CLEANER.register(owner, handle); }

    /**
     * The native call of one wait. A cancel ends the wait: work before the admission stops, and a
     * run that was admitted continues. The worker frees it when the native call returns.
     */
    static final class Call {
        private long pointer;

        Call() {
            pointer = Native.callNew();
            if (pointer == 0) throw new IllegalStateException("The native library gave no call");
        }

        synchronized long pointer() {
            if (pointer == 0) throw new IllegalStateException("The call is freed");
            return pointer;
        }

        /** Ends the wait. It does nothing after the native call returns. */
        synchronized void cancel() {
            if (pointer != 0) Native.callCancel(pointer);
        }

        synchronized void free() {
            if (pointer != 0) Native.callFree(pointer);
            pointer = 0;
        }
    }

    /**
     * Runs a native call on a worker thread, and completes the future on the executor. The work
     * gets the pointer of its call. When the future completes first, by a cancel, a timeout or a
     * value of the program, the call is cancelled.
     */
    static <T> BigipFuture<T> start(Executor completion, LongFunction<T> work) {
        var future = new BigipFuture<T>(completion);
        var call = new Call();
        future.whenComplete((value, failure) -> call.cancel());
        WORKERS.execute(() -> {
            T value = null;
            Throwable failure = null;
            var cause = Callbacks.enter();
            try {
                value = work.apply(call.pointer());
            } catch (Throwable thrown) {
                failure = thrown;
            } finally {
                call.free();
                failure = Callbacks.leave(cause, failure);
            }
            final T result = value;
            final Throwable error = failure;
            Runnable settle = () -> {
                if (error != null) future.completeExceptionally(error);
                else future.complete(result);
            };
            try {
                completion.execute(settle);
            } catch (RejectedExecutionException closed) {
                settle.run();
            }
        });
        return future;
    }

    /**
     * Waits with {@code get}, so a virtual thread parks. It removes the {@link ExecutionException}.
     * An interrupt cancels the call, keeps the interrupt flag and throws {@link CancellationException}.
     */
    static <T> T await(Future<T> future) {
        try {
            return future.get();
        } catch (InterruptedException interrupted) {
            future.cancel(false);
            Thread.currentThread().interrupt();
            var stopped = new CancellationException(
                "The wait stopped. A run that was admitted continues: Transaction.run() gives it."
                    + " A request without a run stopped before the admission");
            stopped.initCause(interrupted);
            throw stopped;
        } catch (ExecutionException failed) {
            var cause = failed.getCause();
            if (cause instanceof RuntimeException unchecked) throw unchecked;
            if (cause instanceof Error error) throw error;
            throw new CompletionException(cause);
        }
    }

    // Values from the native library.

    static String text(Object bytes) { return bytes == null ? null : NativeText.decode((byte[]) bytes); }

    static long number(Object value) { return (Long) value; }

    static Value value(Object tree) {
        if (tree == null) return null;
        var parts = (Object[]) tree;
        return switch ((int) number(parts[0])) {
            case 1 -> new Value.Text(text(parts[1]));
            case 2 -> new Value.Number(number(parts[1]));
            case 3 -> new Value.Flag(number(parts[1]) != 0);
            case 4 -> new Value.Address(text(parts[1]));
            case 5 -> new Value.Endpoint(text(parts[1]));
            case 6 -> {
                var items = new ArrayList<Value>();
                for (var item : (Object[]) parts[1]) items.add(value(item));
                yield new Value.Items(items, text(parts[2]));
            }
            default -> throw new IllegalStateException("Unknown value type " + parts[0]);
        };
    }

    static Field field(Object tree) {
        var field = (Object[]) tree;
        return new Field(text(field[0]), FieldState.values()[(int) number(field[1])],
            Optional.ofNullable(value(field[2])));
    }

    /**
     * Reads an observation. {@code others} gives, by key and then by field, the value of each other
     * driver of the device.
     */
    static Observation observation(Object tree, Map<Key, Map<String, List<SourceDifference.Other>>> others) {
        var parts = (Object[]) tree;
        var key = new Key(text(parts[0]), text(parts[1]));
        var fields = new LinkedHashMap<String, Field>();
        for (var item : (Object[]) parts[5]) {
            var field = field(item);
            fields.put(field.name(), field);
        }
        var pieces = new LinkedHashMap<String, Observation>();
        for (var item : (Object[]) parts[6]) {
            var part = (Object[]) item;
            pieces.put(text(part[0]), observation(part[1], others));
        }
        var sources = new LinkedHashMap<String, String>();
        for (var item : (Object[]) parts[7]) {
            var pair = (Object[]) item;
            sources.put(text(pair[0]), text(pair[1]));
        }
        int presence = (int) number(parts[3]);
        return new Observation(key, text(parts[2]),
            presence > 0 ? Presence.PRESENT : presence == 0 ? Presence.ABSENT : Presence.UNKNOWN,
            parts[4] == null ? OptionalLong.empty() : OptionalLong.of(number(parts[4])), fields, pieces,
            sources, others.getOrDefault(key, Map.of()));
    }

    static View view(Object tree) {
        var parts = (Object[]) tree;
        // One native entry for each other driver of each field: the entries of one field are next to each other.
        var differences = new ArrayList<SourceDifference>();
        var others = new LinkedHashMap<Key, Map<String, List<SourceDifference.Other>>>();
        Key lastKey = null;
        String lastField = null;
        List<SourceDifference.Other> group = null;
        Optional<Field> kept = Optional.empty();
        String keptSource = null;
        for (var item : (Object[]) parts[2]) {
            var entry = (Object[]) item;
            var key = new Key(text(entry[0]), text(entry[1]));
            var name = text(entry[2]);
            if (!key.equals(lastKey) || !name.equals(lastField)) {
                if (group != null) differences.add(new SourceDifference(lastKey, lastField, kept, keptSource, group));
                lastKey = key;
                lastField = name;
                keptSource = text(entry[3]);
                kept = entry[4] == null ? Optional.empty() : Optional.of(field(entry[4]));
                group = new ArrayList<>();
            }
            var other = new SourceDifference.Other(text(entry[5]), field(entry[6]));
            group.add(other);
            others.computeIfAbsent(key, k -> new LinkedHashMap<>()).computeIfAbsent(name, k -> new ArrayList<>())
                .add(other);
        }
        if (group != null) differences.add(new SourceDifference(lastKey, lastField, kept, keptSource, group));
        var objects = new LinkedHashMap<Key, Observation>();
        for (var item : (Object[]) parts[1]) {
            var observed = observation(item, others);
            objects.put(observed.key(), observed);
        }
        return new View(text(parts[0]), objects, differences, parts[3] == null ? 0 : number(parts[3]));
    }

    /**
     * Reads a view, and frees its native view if the read fails. The view owns the native view
     * after the read.
     */
    static View ownedView(Object tree) {
        try {
            return view(tree);
        } catch (RuntimeException | Error failed) {
            var parts = (Object[]) tree;
            if (parts != null && parts[3] != null) Native.viewFree(number(parts[3]));
            throw failed;
        }
    }

    /** Reads a claim: {kind, name, authority, owner, managed, revision or null, digest, actor, approval, at}. */
    static Claim claim(Object tree) {
        if (tree == null) return null;
        var parts = (Object[]) tree;
        var managed = new ArrayList<String>();
        for (var name : (Object[]) parts[4]) managed.add(text(name));
        return new Claim(text(parts[2]), new Key(text(parts[0]), text(parts[1])), text(parts[3]), managed,
            parts[5] == null ? OptionalLong.empty() : OptionalLong.of(number(parts[5])), text(parts[6]),
            text(parts[7]), text(parts[8]), number(parts[9]));
    }

    /** Reads the claims of a call that gives one claim for each key. */
    static List<Claim> claims(Object[] trees) {
        var claims = new ArrayList<Claim>();
        for (var tree : trees) claims.add(claim(tree));
        return List.copyOf(claims);
    }

    /** Reads the claims of a call that gives a claim or none for each key. */
    static List<Optional<Claim>> someClaims(Object[] trees) {
        var claims = new ArrayList<Optional<Claim>>();
        for (var tree : trees) claims.add(Optional.ofNullable(claim(tree)));
        return List.copyOf(claims);
    }

    /** The fields of a native error, from the record that the native library gives. */
    static BigipException.Details details(Object record) { return BigipException.Details.of(text(record)); }

    static List<BigipException> problems(Object[] trees) {
        var problems = new ArrayList<BigipException>();
        for (var tree : trees) problems.add(BigipException.describe(details(tree)));
        return problems;
    }

    static Preview preview(Object tree) {
        var parts = (Object[]) tree;
        var changes = new ArrayList<Change>();
        for (var item : (Object[]) parts[3]) {
            var change = (Object[]) item;
            var path = new ArrayList<String>();
            for (var name : (Object[]) change[2]) path.add(text(name));
            changes.add(new Change(text(change[0]), text(change[1]), path, text(change[3]),
                Optional.ofNullable(value(change[4])), text(change[5]), Optional.ofNullable(value(change[6]))));
        }
        var groups = new ArrayList<Preview.Group>();
        for (var item : (Object[]) parts[7]) {
            var group = (Object[]) item;
            var keys = new ArrayList<Key>();
            for (var pair : (Object[]) group[1]) {
                var key = (Object[]) pair;
                keys.add(new Key(text(key[0]), text(key[1])));
            }
            groups.add(new Preview.Group(text(group[0]), keys));
        }
        return new Preview(text(parts[0]), number(parts[1]) != 0, text(parts[2]), changes,
            problems((Object[]) parts[4]), problems((Object[]) parts[5]), problems((Object[]) parts[6]), groups);
    }

    static RunStatus status(Object tree) {
        var parts = (Object[]) tree;
        return new RunStatus(text(parts[0]), text(parts[1]), number(parts[2]));
    }

    // Values to the native library.

    static Object encode(Desired desired) {
        if (desired == null) return null;
        return switch (desired) {
            case Value.Text text -> NativeText.encode(text.text(), "text");
            case Value.Number number -> number.value();
            case Value.Flag flag -> flag.value();
            case Value.Address address -> NativeText.encode(address.text(), "address");
            case Value.Endpoint endpoint -> NativeText.encode(endpoint.text(), "endpoint");
            case Value.Items items -> items.items().stream().map(Front::encode).toArray();
            case Pending pending -> throw new IllegalArgumentException("A pending value is not a value");
            case Desired.Null nothing -> null;
        };
    }

    static byte[][] texts(List<String> texts, String what) {
        return texts.stream().map(text -> NativeText.encode(text, what)).toArray(byte[][]::new);
    }

    /** The parts of a desired object for {@code add} and {@code converge}. */
    record Fields(byte[][] names, Object[] values, byte[][] pending) {
        static Fields of(Map<String, ? extends Desired> desired) {
            int count = desired.size(), i = 0;
            var fields = new Fields(new byte[count][], new Object[count], new byte[count][]);
            for (var entry : desired.entrySet()) {
                fields.names[i] = NativeText.encode(entry.getKey(), "field");
                if (entry.getValue() instanceof Pending pending) {
                    fields.pending[i] = NativeText.encode(pending.source(), "source");
                } else {
                    fields.values[i] = encode(entry.getValue());
                }
                i++;
            }
            return fields;
        }
    }

    /** The native calls. Each one that fails throws the exception of {@link #error}. */
    static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private Native() {}

        /** Makes the exception of a native error. The native library calls it. */
        private static RuntimeException error(byte[] record) { return BigipException.of(details(record)); }

        static native long callNew();
        static native void callCancel(long call);
        static native void callFree(long call);

        static native long profilesNew();
        static native void profilesFree(long profiles);
        static native void profilesAddFixture(long profiles, byte[] authority, long fixture);
        static native void profilesAddDriver(long profiles, byte[] authority, Object driver, boolean verifiesTls);
        static native void profilesAddArchive(long profiles, byte[] authority, byte[] name, byte[] content);
        static native long profileFixture(long fixture);
        static native long profileFixtureTmsh(long fixture);
        static native long profileDriver(Object driver, boolean verifiesTls);
        static native long profileOrdered(long[] parts);
        static native void profileFree(long profile);
        static native void profilesAdd(long profiles, byte[] authority, long profile);
        static native long providersInMemory();
        static native long providersJournal(byte[] directory);
        static native void providersSetSecrets(long providers, Object resolver);
        static native void providersFree(long providers);

        static native long adaptorOpen(long profiles, long providers);
        static native void adaptorFree(long adaptor);
        static native long adaptorDevice(long adaptor, byte[] authority);
        static native long adaptorRun(long adaptor, byte[] id, long call);
        static native Object[] adaptorRecover(long adaptor, long call);

        static native void deviceFree(long device);
        static native byte[][] deviceKey(long device, byte[] kind, byte[] path);
        static native Object[] deviceLoad(long device, byte[] kind, byte[][] keyKinds, byte[][] keyNames,
                                          byte[][] follow, boolean whole, long call);
        static native long deviceTransaction(long device, byte[] requestId);
        static native long deviceRestore(long device, byte[] stored);
        static native Object[] deviceAdopt(long device, byte[][] keyKinds, byte[][] keyNames, byte[] owner,
                                           byte[][] managed, byte[] actor, byte[] approval, long view, long call);
        static native Object[] deviceClaims(long device, byte[][] keyKinds, byte[][] keyNames);
        static native Object[] deviceRelinquish(long device, byte[][] keyKinds, byte[][] keyNames, byte[] owner,
                                                byte[] actor, byte[] approval);

        static native void viewFree(long view);

        static native void transactionFree(long tx);
        static native byte[] transactionRequestId(long tx);
        static native void transactionSetOwner(long tx, byte[] owner);
        static native void transactionSet(long tx, long device, byte[] kind, byte[] name, byte[][] path, Object value);
        static native void transactionClear(long tx, long device, byte[] kind, byte[] name, byte[][] path);
        static native void transactionPending(long tx, long device, byte[] kind, byte[] name, byte[][] path,
                                              byte[] source);
        static native void transactionAdd(long tx, long device, byte[] kind, byte[] name, byte[][] names,
                                          Object[] values, byte[][] pending);
        static native void transactionDelete(long tx, long device, byte[] kind, byte[] name);
        static native void transactionActivation(long tx, long device, byte[] kind, byte[] name, byte[] mode);
        static native void transactionConverge(long tx, long device, byte[] kind, byte[] name, byte[][] names,
                                               Object[] values, byte[][] pending, byte[][] managed);
        static native void transactionSecret(long tx, long device, byte[] kind, byte[] name, byte[][] path,
                                             byte[] secret, byte[] source, byte[] version);
        static native byte[] transactionStored(long tx);
        static native void transactionLoad(long tx, long call);
        static native Object[] transactionPreview(long tx);
        static native Object[] transactionCheck(long tx);
        static native void transactionAcceptIrreversible(long tx);
        static native void transactionAcceptOrdered(long tx);
        static native void transactionForbidIrreversible(long tx);
        static native Object[] transactionQualify(long tx, long call);
        static native long transactionSubmit(long tx, long call);
        static native long transactionCommit(long tx, long call);
        static native long transactionPrepare(long tx, long call);
        static native void transactionSetHoldLimit(long tx, long seconds);
        static native long transactionRun(long tx);

        static native void preparedFree(long prepared);
        static native long preparedRun(long prepared);
        static native Object[] preparedPreview(long prepared);
        static native long preparedCommit(long prepared, long call);
        static native Object[] preparedStop(long prepared, long call);

        static native void runFree(long run);
        static native byte[] runId(long run);
        static native Object[] runStatus(long run, long call);
        static native long runOutcome(long run, long call);
        static native Object[] runStop(long run, long call);

        static native void outcomeFree(long outcome);
        static native boolean outcomeCommitted(long outcome);
        static native byte[] outcomeAttempt(long outcome);
        static native long outcomeRun(long outcome);
        static native void outcomeAcceptIrreversible(long outcome);
        static native void outcomeAcceptOrdered(long outcome);
        static native void outcomeForbidIrreversible(long outcome);
        static native long outcomeRevert(long outcome, long call);
    }
}

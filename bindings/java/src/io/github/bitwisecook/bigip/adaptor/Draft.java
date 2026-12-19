// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.Collection;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.secret.SecretToken;

/**
 * The edits of a transaction, which are the same in the sync and the async form. They do no I/O.
 * A transaction has one owner: a second concurrent user gets {@code bigip.transaction.busy}.
 *
 * <p>A path names a field, such as {@code List.of("members", "/Common/web1:80", "ratio")}. A null
 * is not a value: {@link #clear} gives the field back its default.
 */
public abstract sealed class Draft implements AutoCloseable permits Transaction, AsyncTransaction {
    final Front.Handle handle;
    private final Cleaner.Cleanable cleanable;
    final AsyncDevice device;
    private final String requestId;

    Draft(AsyncDevice device, long pointer) {
        handle = new Front.Handle("transaction", pointer, Front.Native::transactionFree);
        cleanable = Front.own(this, handle);
        this.device = device;
        requestId = Front.text(handle.use(Front.Native::transactionRequestId));
    }

    /** {@return the request ID. A second submit with the same ID finds the same run} */
    public String requestId() { return requestId; }

    @FunctionalInterface
    private interface Edit {
        void apply(long tx, long device, byte[] kind, byte[] name);
    }

    private void edit(Key key, Edit edit) {
        Objects.requireNonNull(key, "key");
        var kind = NativeText.encode(key.kind(), "kind");
        var name = NativeText.encode(key.name(), "name");
        handle.use(tx -> device.handle.use(dev -> {
            edit.apply(tx, dev, kind, name);
            return null;
        }));
    }

    private static byte[][] path(List<String> path) { return Front.texts(path, "path"); }

    /**
     * Sets a field.
     *
     * @param key object
     * @param path path of the field
     * @param value value. Null is refused with {@code bigip.c.argument}
     */
    public void set(Key key, List<String> path, Value value) {
        var names = path(path);
        var encoded = Front.encode(value);
        edit(key, (tx, dev, kind, name) -> Front.Native.transactionSet(tx, dev, kind, name, names, encoded));
    }

    /**
     * Sets a field to a whole number.
     *
     * @param key object
     * @param path path of the field
     * @param value value
     */
    public void set(Key key, List<String> path, long value) { set(key, path, Value.of(value)); }

    /**
     * Sets a field to text.
     *
     * @param key object
     * @param path path of the field
     * @param value value
     */
    public void set(Key key, List<String> path, String value) { set(key, path, Value.of(value)); }

    /**
     * Sets a flag.
     *
     * @param key object
     * @param path path of the field
     * @param value value
     */
    public void set(Key key, List<String> path, boolean value) { set(key, path, Value.of(value)); }

    /**
     * Gives a field back its default.
     *
     * @param key object
     * @param path path of the field
     */
    public void clear(Key key, List<String> path) {
        var names = path(path);
        edit(key, (tx, dev, kind, name) -> Front.Native.transactionClear(tx, dev, kind, name, names));
    }

    /**
     * Marks a value that another resource gives later. Qualify refuses until a later edit gives it.
     *
     * @param key object
     * @param path path of the field
     * @param source the resource that gives it
     */
    public void pending(Key key, List<String> path, String source) {
        var names = path(path);
        var from = NativeText.encode(source, "source");
        edit(key, (tx, dev, kind, name) -> Front.Native.transactionPending(tx, dev, kind, name, names, from));
    }

    /**
     * Creates an object with these fields.
     *
     * @param key object
     * @param fields value of each field, in order
     */
    public void add(Key key, Map<String, ? extends Desired> fields) {
        var parts = Front.Fields.of(fields);
        edit(key, (tx, dev, kind, name) ->
            Front.Native.transactionAdd(tx, dev, kind, name, parts.names(), parts.values(), parts.pending()));
    }

    /**
     * Deletes an object.
     *
     * @param key object
     */
    public void delete(Key key) {
        edit(key, (tx, dev, kind, name) -> Front.Native.transactionDelete(tx, dev, kind, name));
    }

    /**
     * Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes into
     * effect: {@code copy} or {@code in-place}. With {@code in-place} the store and the apply run
     * before the switch, and {@link Preview#inPlace} lists the owner. An activation for another kind
     * is the blocker {@code bigip.activation.kind}. No I/O.
     *
     * @param key owner
     * @param mode {@code copy} or {@code in-place}
     */
    public void activation(Key key, String mode) {
        var text = NativeText.encode(mode, "mode");
        edit(key, (tx, dev, kind, name) -> Front.Native.transactionActivation(tx, dev, kind, name, text));
    }

    /**
     * Makes exactly the given fields have their desired values. A field that is not given does not
     * change. {@link Desired#none()} clears a field.
     *
     * @param key object
     * @param desired desired value of each field
     */
    public void converge(Key key, Map<String, ? extends Desired> desired) { converge(key, desired, null); }

    /**
     * Makes each managed field have its desired value. A managed field with no desired value is
     * cleared, and a field that is not managed does not change.
     *
     * @param key object
     * @param desired desired value of each field
     * @param managed the managed fields, or null for exactly the fields of {@code desired}
     */
    public void converge(Key key, Map<String, ? extends Desired> desired, Collection<String> managed) {
        var parts = Front.Fields.of(desired);
        var names = managed == null ? null : Front.texts(List.copyOf(managed), "field");
        edit(key, (tx, dev, kind, name) -> Front.Native.transactionConverge(tx, dev, kind, name, parts.names(),
            parts.values(), parts.pending(), names));
    }

    /**
     * Sets a field for a secret to a token. Only the driver gets the value, from the resolver of the
     * providers, just before the send, and only through a driver that verifies the device.
     *
     * @param key object
     * @param path path of the field, such as {@code List.of("password")}
     * @param token secret
     */
    public void secret(Key key, List<String> path, SecretToken token) {
        Objects.requireNonNull(token, "token");
        var names = path(path);
        var secret = NativeText.encode(token.secret(), "secret");
        var source = token.source().map(text -> NativeText.encode(text, "source")).orElse(null);
        var version = token.version().map(text -> NativeText.encode(text, "version")).orElse(null);
        edit(key, (tx, dev, kind, name) ->
            Front.Native.transactionSecret(tx, dev, kind, name, names, secret, source, version));
    }

    /**
     * Returns the stored form of the preview, as JSON with no secret. {@code device.restore} reads
     * it, also in another process.
     *
     * @return the stored form
     */
    public String stored() { return Front.text(handle.use(Front.Native::transactionStored)); }

    /** {@return every reason why the end result of the edits is not valid. No I/O} */
    public List<BigipException> check() {
        return List.copyOf(Front.problems(handle.use(Front.Native::transactionCheck)));
    }

    /** {@return the preview of the edits on the baseline that the transaction read. No I/O} */
    public Preview preview() { return Front.preview(handle.use(Front.Native::transactionPreview)); }

    /** Accepts the steps that {@link Preview#irreversible} lists. Else a commit refuses them. No I/O. */
    public void acceptIrreversible() {
        handle.use(tx -> {
            Front.Native.transactionAcceptIrreversible(tx);
            return null;
        });
    }

    /**
     * Accepts an ordered plan: a change that no single driver carries runs as the groups that
     * {@link Preview#groups} lists, each in its own native transaction, not as one switch. Else
     * submit, commit and prepare refuse it with {@code bigip.plan.ordered}. No I/O.
     */
    public void acceptOrdered() {
        handle.use(tx -> {
            Front.Native.transactionAcceptOrdered(tx);
            return null;
        });
    }

    /** Refuses each step that has no inverse, also after an accept. No I/O. */
    public void forbidIrreversible() {
        handle.use(tx -> {
            Front.Native.transactionForbidIrreversible(tx);
            return null;
        });
    }

    /**
     * Changes objects for an owner. A claim of another owner is a blocker of the preview, and a
     * commit fails with {@code bigip.ownership.other}. Without an owner, a transaction changes only
     * unclaimed objects. No I/O.
     *
     * @param owner owner, such as an application
     */
    public void setOwner(String owner) {
        var text = NativeText.encode(owner, "owner");
        handle.use(tx -> {
            Front.Native.transactionSetOwner(tx, text);
            return null;
        });
    }

    /**
     * Sets how long a prepared transaction waits for the program. When this time is over, the run
     * aborts. No I/O.
     *
     * @param seconds the hold limit in seconds. It must not be negative
     */
    public void setHoldLimit(long seconds) {
        if (seconds < 0) throw new IllegalArgumentException("A hold limit must not be negative");
        handle.use(tx -> {
            Front.Native.transactionSetHoldLimit(tx, seconds);
            return null;
        });
    }

    BigipFuture<Void> loadOn(Executor executor) {
        return Front.start(executor, call -> handle.use(tx -> {
            Front.Native.transactionLoad(tx, call);
            return null;
        }));
    }

    BigipFuture<Preview> qualifyOn(Executor executor) {
        return Front.start(executor, call -> Front.preview(
            handle.use(tx -> Front.Native.transactionQualify(tx, call))));
    }

    BigipFuture<AsyncRun> submitOn(Executor executor) {
        return Front.start(executor, call -> new AsyncRun(
            handle.use(tx -> Front.Native.transactionSubmit(tx, call)), executor));
    }

    BigipFuture<AsyncOutcome> commitOn(Executor executor) {
        return Front.start(executor, call -> new AsyncOutcome(
            handle.use(tx -> Front.Native.transactionCommit(tx, call)), executor));
    }

    BigipFuture<AsyncPrepared> prepareOn(Executor executor) {
        return Front.start(executor, call -> new AsyncPrepared(
            handle.use(tx -> Front.Native.transactionPrepare(tx, call)), executor));
    }

    Optional<AsyncRun> runOn(Executor executor) {
        long run = handle.use(Front.Native::transactionRun);
        return run == 0 ? Optional.empty() : Optional.of(new AsyncRun(run, executor));
    }

    /**
     * Frees the transaction. A draft without a submit is discarded. A submitted run continues, and
     * a wait that is in progress ends first.
     */
    @Override
    public void close() { cleanable.clean(); }
}

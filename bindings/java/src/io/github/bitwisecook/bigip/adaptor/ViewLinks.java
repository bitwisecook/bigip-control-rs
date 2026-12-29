// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;


import java.math.BigInteger;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.function.LongConsumer;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.InvalidException;

/**
 * The links of a view by the names of the catalogue, and the reasons why a view has no value. The
 * classes of the model use it. Use it for a kind or a field that a program gets at run time. No I/O.
 */
public final class ViewLinks {
    private final View view;

    ViewLinks(View view) { this.view = view; }

    /**
     * One link, or one user.
     *
     * @param name full name of the target, or an empty text for a link that is not set
     * @param target key of the target or of the user, or empty for a link that leads to no object
     * @param field catalogue name of the field that has the link
     * @param reason short reason of a link that leads to no object, such as {@code not-loaded}
     * @param error error of a link that leads to no object
     */
    public record Entry(String name, Optional<Key> target, String field, Optional<String> reason,
                        Optional<BigipException> error) {
        /** {@return false for a field that has no link} */
        public boolean isSet() { return !reason.equals(Optional.of("not-configured")); }
    }

    /**
     * The users of an object.
     *
     * @param entries each user
     * @param complete true if the load read every kind that can use the object
     */
    public record Found(List<Entry> entries, boolean complete) {}

    @FunctionalInterface
    private interface Call<T> {
        T on(long view);
    }

    private <T> T use(Call<T> call) {
        if (view.handle == null) throw new IllegalStateException("The view is not from a load");
        return view.handle.use(call::on);
    }

    private static byte[] optional(String text, String what) { return text == null ? null : NativeText.encode(text, what); }

    private static Found found(Object[] tree) {
        var entries = new ArrayList<Entry>();
        for (var item : (Object[]) tree[1]) {
            var parts = (Object[]) item;
            entries.add(new Entry(Objects.requireNonNullElse(FromNative.text(parts[0]), ""),
                Optional.ofNullable(parts[1]).map(FromNative::key), FromNative.text(parts[2]),
                Optional.ofNullable(FromNative.text(parts[3])),
                Optional.ofNullable(parts[4]).map(record -> BigipException.describe(FromNative.details(record)))));
        }
        return new Found(List.copyOf(entries), FromNative.number(tree[0]) != 0);
    }

    /**
     * Returns the links of a field, in the order of the device.
     *
     * @param object key of the object, or of a part of it
     * @param field catalogue name of the field
     * @param through link field of each part, or null if the field itself has the links
     * @param kind only the targets of this kind, or null for each link
     * @return the links
     */
    public List<Entry> of(Key object, String field, String through, String kind) {
        var key = ToNative.key(object);
        var name = NativeText.encode(field, "field");
        var part = optional(through, "field");
        var wanted = optional(kind, "kind");
        return found(use(pointer -> Native.viewLinks(pointer, key, name, part, wanted))).entries();
    }

    /**
     * Returns the objects that use an object.
     *
     * @param object key of the object
     * @return the users
     */
    public Found users(Key object) {
        var key = ToNative.key(object);
        return found(use(pointer -> Native.viewUsers(pointer, key)));
    }

    private void check(LongConsumer call) {
        // A view that a program made has only the values that it was given.
        if (view.handle == null) return;
        view.handle.use(pointer -> {
            call.accept(pointer);
            return null;
        });
    }

    /**
     * Throws the reason why a field has no value to read. A field with a value and a field that is not
     * set have no reason.
     *
     * @param object key of the object, or of a part of it
     * @param field catalogue name of the field
     */
    public void requireField(Key object, String field) {
        if (view.handle == null) {
            var state = view.observation(object).flatMap(found -> found.field(field)).map(Field::state)
                .orElse(FieldState.UNREAD);
            if (state == FieldState.UNREAD || state == FieldState.OPAQUE) {
                throw InvalidException.of("bigip.view.not-loaded", object + " " + field + ": the view does not have it");
            }
        }
        var key = ToNative.key(object);
        var name = NativeText.encode(field, "field");
        check(pointer -> Native.viewCheckField(pointer, key, name));
    }

    /**
     * Throws the reason why the parts of an object are not the full list.
     *
     * @param object key of the object
     * @param field catalogue name of the field, such as {@code members}
     * @param kind kind of the parts, such as {@code ltm/pool/members}
     */
    public void requireParts(Key object, String field, String kind) {
        var key = ToNative.key(object);
        var name = NativeText.encode(field, "field");
        var part = NativeText.encode(kind, "kind");
        check(pointer -> Native.viewCheckParts(pointer, key, name, part));
    }

    /**
     * Throws the reason why the objects of a kind are not the full list.
     *
     * @param kind catalogue kind
     */
    public void requireKind(String kind) {
        var name = NativeText.encode(kind, "kind");
        check(pointer -> Native.viewCheckKind(pointer, name));
    }

    /**
     * Throws the reason why the view cannot tell if an object exists.
     *
     * @param object key of the object
     */
    public void requireObject(Key object) {
        var kind = NativeText.encode(object.kind(), "kind");
        var name = object.name().isEmpty() ? null : NativeText.encode(object.name(), "name");
        check(pointer -> Native.viewCheckObject(pointer, kind, name));
    }

    /**
     * Returns whether a certificate and a key have the same public key.
     *
     * @param certificate key of the certificate, in this view
     * @param keys view of the key
     * @param key key of the key
     * @return true if they are a pair
     * @throws BigipException if a source does not give one of the public keys
     */
    public boolean isPair(Key certificate, View keys, Key key) {
        var first = ToNative.key(certificate);
        var second = ToNative.key(key);
        return use(own -> keys.links().use(other -> Native.viewIsPair(own, first, other, second)));
    }

    /** What {@link #variable} reads of a database variable. */
    public enum VariablePart {
        /** Only the range, also for a secret. */
        RANGE,
        /** The value. */
        VALUE,
        /** The default of the device. */
        DEFAULT
    }

    /**
     * A database variable, with the numbers of {@code bigip/control.h} for its types.
     *
     * @param type type of the value
     * @param flag the value of a flag
     * @param text text of the value, or empty for no value
     * @param range type of the range
     * @param min smallest number, or empty
     * @param max largest number, or empty
     * @param words words of the range
     * @param shown the range as text
     */
    public record Variable(int type, boolean flag, Optional<String> text, int range, Optional<BigInteger> min,
                           Optional<BigInteger> max, List<String> words, String shown) {}

    /**
     * Reads a database variable in its own type.
     *
     * @param object key of the variable
     * @param part what to read
     * @return the value and the range
     * @throws BigipException if the source does not give them, or for the value of a secret
     */
    public Variable variable(Key object, VariablePart part) {
        var key = ToNative.key(object);
        var tree = use(pointer -> Native.viewVariable(pointer, key, part.ordinal()));
        return new Variable((int) FromNative.number(tree[0]), FromNative.number(tree[1]) != 0,
            Optional.ofNullable(FromNative.text(tree[2])), (int) FromNative.number(tree[3]),
            Optional.ofNullable(FromNative.text(tree[4])).map(BigInteger::new),
            Optional.ofNullable(FromNative.text(tree[5])).map(BigInteger::new),
            Arrays.stream((Object[]) tree[6]).map(FromNative::text).toList(), FromNative.text(tree[7]));
    }

    /** {@return the error of each kind that the device refused, for a load with {@code partial}} */
    public Map<String, BigipException> refused() {
        var refused = new LinkedHashMap<String, BigipException>();
        if (view.handle == null) return refused;
        for (var kind : use(Native::viewRefused)) {
            var name = FromNative.text(kind);
            try {
                requireKind(name);
            } catch (BigipException error) {
                refused.put(name, error);
            }
        }
        return Collections.unmodifiableMap(refused);
    }
}

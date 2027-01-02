// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import io.github.bitwisecook.bigip.adaptor.Draft;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.secret.SecretToken;

/**
 * The base of the edit classes: the changes to one object, held in a transaction. Each kind that the
 * library can manage has one, such as {@link io.github.bitwisecook.bigip.model.ltm.PoolEdit}. A
 * setter sets a field, and a {@code clear} method gives it back its default. The edits do no I/O.
 *
 * <pre>{@code
 * new PoolEdit(tx, pool)
 *     .setDescription("checkout")
 *     .setLoadBalancingMode(Pool.LoadBalancingMode.ROUND_ROBIN)
 *     .clearSlowRampTime();
 * tx.commit();
 * }</pre>
 *
 * <p>An edit holds only changes, so it has no getters: read the field from the object. A setter
 * refuses null with {@link NullPointerException}. A field that the device sets has no setter.
 */
public abstract class Edit implements Target {
    private static final String MEMBERS = "ltm/pool/members";

    private final Draft tx;
    private final Key key;
    private final List<String> path;

    /**
     * Edits an object in a transaction.
     *
     * @param kind kind of the class
     * @param tx transaction, sync or async
     * @param target the object, or its name
     * @throws IllegalArgumentException if the target has another kind
     */
    protected Edit(String kind, Draft tx, Target target) {
        this.tx = Objects.requireNonNull(tx, "tx");
        key = target.ref();
        if (!key.kind().equals(kind)) {
            throw new IllegalArgumentException(getClass().getSimpleName() + " edits " + kind + ", not " + key.kind());
        }
        path = List.of();
    }

    /**
     * Edits one part of an object, such as a member of a pool.
     *
     * @param owner edit of the object
     * @param field catalogue name of the parts, such as {@code members}
     * @param name name of the part, such as {@code /Common/web1:80}
     */
    protected Edit(Edit owner, String field, String name) {
        tx = owner.tx;
        key = owner.key;
        var names = new ArrayList<>(owner.path);
        names.add(Objects.requireNonNull(field, "field"));
        names.add(Objects.requireNonNull(name, "name"));
        path = List.copyOf(names);
    }

    /** {@return the key of the object. For a part, it is the key of the object that owns it} */
    @Override
    public final Key ref() { return key; }

    private List<String> at(String id) {
        var names = new ArrayList<>(path);
        names.add(id);
        return names;
    }

    private void set(String id, Value value) { tx.set(key, at(id), value); }

    private static <T> T present(String id, T value) {
        return Objects.requireNonNull(value, () -> id + ": null is not a value; call the clear method");
    }

    /**
     * Sets a field to text.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, String value) { set(id, Value.of(present(id, value))); }

    /**
     * Sets a field to a whole number.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, long value) { set(id, Value.of(value)); }

    /**
     * Sets a flag.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, boolean value) { set(id, Value.of(value)); }

    /**
     * Sets a field to a whole number or to a word.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, NumberOrWord value) {
        switch (present(id, value)) {
            case NumberOrWord.Number(long number) -> change(id, number);
            case NumberOrWord.Text(String word) -> change(id, word);
        }
    }

    /**
     * Sets a field to one of its words.
     *
     * @param id catalogue name
     * @param value value
     * @throws IllegalArgumentException for {@code UNRECOGNISED}, which has no text
     */
    protected final void change(String id, Word value) {
        var text = present(id, value).text();
        if (text.isEmpty()) throw new IllegalArgumentException(id + ": " + value + " is not a word of the field");
        change(id, text);
    }

    /**
     * Sets a field to a value, or to a text in its place.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, ValueOrText<?> value) { change(id, present(id, value).toString()); }

    /**
     * Sets a list.
     *
     * @param id catalogue name
     * @param items items, in order
     */
    protected final void changeList(String id, List<?> items) {
        set(id, Value.list(present(id, items).stream().map(item -> item(id, item)).toList()));
    }

    private static Value item(String id, Object item) {
        if (item instanceof NumberOrWord.Number(long number)) return Value.of(number);
        var text = item instanceof Word word ? word.text() : item.toString();
        if (text.isEmpty()) throw new IllegalArgumentException(id + ": " + item + " is not an item of the list");
        return Value.of(text);
    }

    /**
     * Sets a field to a time.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, Instant value) { change(id, present(id, value).getEpochSecond()); }

    /**
     * Sets an address.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, Address value) {
        set(id, new Value.Address(present(id, value).toString()));
    }

    /**
     * Sets an address and its port.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, Endpoint value) {
        set(id, new Value.Endpoint(present(id, value).toString()));
    }

    /**
     * Sets a network.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, Network value) { change(id, present(id, value).toString()); }

    /**
     * Sets the destination of a monitor.
     *
     * @param id field of the catalogue
     * @param value the value
     */
    protected final void change(String id, ProbeTarget value) { change(id, present(id, value).toString()); }

    /**
     * Sets a monitor rule.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, MonitorRule value) { change(id, present(id, value).toString()); }

    /**
     * Sets a secret field to a token. Only the driver gets the value.
     *
     * @param id catalogue name
     * @param token token
     */
    protected final void change(String id, SecretToken token) { tx.secret(key, at(id), present(id, token)); }

    private static String name(String id, Target target, String[] kinds) {
        var ref = present(id, target).ref();
        if (kinds.length != 0 && !List.of(kinds).contains(ref.kind())) {
            throw new IllegalArgumentException(id + " takes " + String.join(" or ", kinds) + ", not " + ref.kind());
        }
        return ref.name();
    }

    /**
     * Sets a link.
     *
     * @param id catalogue name
     * @param target the object, or its name
     * @param kinds kinds that the field permits, or none if the compiler checked the kind
     * @throws IllegalArgumentException if the target has another kind
     */
    protected final void change(String id, Target target, String... kinds) { change(id, name(id, target, kinds)); }

    /**
     * Sets a list of links.
     *
     * @param id catalogue name
     * @param targets the objects, or their names, in order
     * @param kinds kinds that the field permits, or none if the compiler checked the kind
     * @throws IllegalArgumentException if a target has another kind
     */
    protected final void change(String id, List<? extends Target> targets, String... kinds) {
        set(id, Value.list(present(id, targets).stream().map(target -> Value.of(name(id, target, kinds))).toList()));
    }

    /**
     * Gives a field back its default.
     *
     * @param id catalogue name
     */
    protected final void clearField(String id) { tx.clear(key, at(id)); }

    /**
     * Returns the edits of the parts of a field.
     *
     * @param <E> the edit class of the part
     * @param id catalogue name of the parts
     * @param kind kind of the parts
     * @param part constructor of the edit class of the part
     * @return the parts
     */
    protected final <E extends Edit> PartsEdit<E> parts(String id, String kind, PartsEdit.Part<E> part) {
        return new PartsEdit<>(this, id, kind, part);
    }

    /** The full name of a part: a pool member without a partition is in the partition of its pool. */
    String full(String kind, String name) {
        Objects.requireNonNull(name, "name");
        if (!kind.equals(MEMBERS) || name.startsWith("/")) return name;
        return "/" + (key.name().startsWith("/") ? key.name().split("/")[1] : "Common") + "/" + name;
    }

    void remove(String kind, String name) { tx.delete(key.part(kind, full(kind, name))); }

    /** {@return the class, the key and the path, for people} */
    @Override
    public String toString() {
        return getClass().getSimpleName() + "[" + key + (path.isEmpty() ? "" : " " + String.join("/", path)) + "]";
    }
}

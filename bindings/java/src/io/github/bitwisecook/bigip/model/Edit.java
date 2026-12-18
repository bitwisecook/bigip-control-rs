// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import io.github.bitwisecook.bigip.adaptor.Draft;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.Value;

/**
 * The base of the generated edit classes: the changes to one object, held in a transaction. Each
 * kind that the library can manage has one, such as
 * {@link io.github.bitwisecook.bigip.model.ltm.PoolEdit}. A setter sets a field, and a
 * {@code clear} method gives it back its default. The edits do no I/O.
 *
 * <pre>{@code
 * var edit = new PoolEdit(tx, pool.key());
 * edit.setDescription("checkout");
 * edit.members().get("/Common/web1:80").setRatio(5);
 * edit.clearSlowRampTime();
 * tx.commit();
 * }</pre>
 *
 * <p>An edit holds only changes, so it has no getters: read the field from the view. A setter
 * refuses null with {@link NullPointerException}. A field that the device sets has no setter.
 */
public abstract class Edit {
    private final Draft tx;
    private final Key key;
    private final List<String> path;

    /**
     * Edits an object in a transaction.
     *
     * @param kind kind of the class
     * @param tx transaction, sync or async
     * @param key key of the object
     * @throws IllegalArgumentException if the key has another kind
     */
    protected Edit(String kind, Draft tx, Key key) {
        Objects.requireNonNull(tx, "tx");
        Objects.requireNonNull(key, "key");
        if (!key.kind().equals(kind)) {
            throw new IllegalArgumentException(getClass().getSimpleName() + " edits " + kind + ", not " + key.kind());
        }
        this.tx = tx;
        this.key = key;
        this.path = List.of();
    }

    /**
     * Edits one part of an object, such as a member of a pool.
     *
     * @param owner edit of the object
     * @param field catalogue name of the parts, such as {@code members}
     * @param name name of the part, such as {@code /Common/web1:80}
     */
    protected Edit(Edit owner, String field, String name) {
        Objects.requireNonNull(owner, "owner");
        tx = owner.tx;
        key = owner.key;
        var names = new ArrayList<>(owner.path);
        names.add(Objects.requireNonNull(field, "field"));
        names.add(Objects.requireNonNull(name, "name"));
        path = List.copyOf(names);
    }

    /** {@return the key of the object. For a part, it is the key of the object that owns it} */
    public final Key key() { return key; }

    private List<String> at(String id) {
        var names = new ArrayList<>(path);
        names.add(id);
        return names;
    }

    /**
     * Sets a field.
     *
     * @param id catalogue name
     * @param value value
     */
    protected final void change(String id, Value value) { tx.set(key, at(id), value); }

    /**
     * Sets a field to text.
     *
     * @param id catalogue name
     * @param value value
     * @param clear name of the method that clears the field, for the error
     * @throws NullPointerException if the value is null
     */
    protected final void change(String id, String value, String clear) {
        change(id, Value.of(Objects.requireNonNull(value, () -> id + ": null is not a value; call " + clear)));
    }

    /**
     * Sets a list of names, such as the names of links.
     *
     * @param id catalogue name
     * @param names names, in order
     * @param clear name of the method that clears the field, for the error
     * @throws NullPointerException if the list or a name is null
     */
    protected final void change(String id, List<String> names, String clear) {
        Objects.requireNonNull(names, () -> id + ": null is not a value; call " + clear);
        change(id, Value.list(names.stream().map(Value::of).toList()));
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
     * @param part constructor of the edit class of the part
     * @return the parts
     */
    protected final <E extends Edit> PartsEdit<E> parts(String id, PartsEdit.Part<E> part) {
        return new PartsEdit<>(this, id, part);
    }

    /** {@return the class, the key and the path, for people} */
    @Override
    public String toString() {
        return getClass().getSimpleName() + "[" + key + (path.isEmpty() ? "" : " " + String.join("/", path)) + "]";
    }
}

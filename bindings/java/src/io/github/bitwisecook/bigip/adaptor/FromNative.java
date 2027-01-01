// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalLong;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.errors.BigipException;

/** Values from the native library. */
final class FromNative {
    private FromNative() {}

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

    /** Reads a key: {kind, name, the key of its object or null}. */
    static Key key(Object tree) {
        var parts = (Object[]) tree;
        return new Key(text(parts[0]), text(parts[1]), Optional.ofNullable(parts[2]).map(FromNative::key));
    }

    static Field field(Object tree) {
        var field = (Object[]) tree;
        return new Field(text(field[0]), FieldState.values()[(int) number(field[1])],
            Optional.ofNullable(value(field[2])));
    }

    private static ObjectClassification classification(Object tree) {
        if (tree == null) return ObjectClassification.Unknown.INSTANCE;
        var marker = (Object[]) tree;
        var kind = switch ((int) number(marker[0])) {
            case 1 -> ObjectClassification.Kind.SYSTEM;
            case 2 -> ObjectClassification.Kind.USER;
            default -> throw new IllegalStateException("Invalid native object classification");
        };
        var revision = marker[3] == null ? OptionalLong.empty() : OptionalLong.of(number(marker[3]));
        return new ObjectClassification.Known(kind, text(marker[1]), text(marker[2]), revision);
    }

    /**
     * Reads an observation. {@code others} gives, by key and then by field, the value of each other
     * driver of the device.
     */
    static Observation observation(Object tree, Map<Key, Map<String, List<SourceDifference.Other>>> others) {
        var parts = (Object[]) tree;
        var key = key(parts[0]);
        var fields = new LinkedHashMap<String, Field>();
        for (var item : (Object[]) parts[4]) {
            var field = field(item);
            fields.put(field.name(), field);
        }
        var pieces = new LinkedHashMap<String, Observation>();
        for (var item : (Object[]) parts[5]) {
            var part = (Object[]) item;
            pieces.put(text(part[0]), observation(part[1], others));
        }
        var sources = new LinkedHashMap<String, String>();
        for (var item : (Object[]) parts[6]) {
            var pair = (Object[]) item;
            sources.put(text(pair[0]), text(pair[1]));
        }
        int presence = (int) number(parts[2]);
        return new Observation(key, text(parts[1]),
            presence > 0 ? Presence.PRESENT : presence == 0 ? Presence.ABSENT : Presence.UNKNOWN,
            parts[3] == null ? OptionalLong.empty() : OptionalLong.of(number(parts[3])), fields, pieces,
            sources, others.getOrDefault(key, Map.of()), classification(parts.length > 7 ? parts[7] : null));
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
            var key = key(entry[0]);
            var name = text(entry[1]);
            if (!key.equals(lastKey) || !name.equals(lastField)) {
                if (group != null) differences.add(new SourceDifference(lastKey, lastField, kept, keptSource, group));
                lastKey = key;
                lastField = name;
                keptSource = text(entry[2]);
                kept = entry[3] == null ? Optional.empty() : Optional.of(field(entry[3]));
                group = new ArrayList<>();
            }
            var other = new SourceDifference.Other(text(entry[4]), field(entry[5]));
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

    /** Reads a claim: {key, authority, owner, managed, revision or null, digest, actor, approval, at}. */
    static Claim claim(Object tree) {
        if (tree == null) return null;
        var parts = (Object[]) tree;
        var managed = new ArrayList<String>();
        for (var name : (Object[]) parts[3]) managed.add(text(name));
        return new Claim(text(parts[1]), key(parts[0]), text(parts[2]), managed,
            parts[4] == null ? OptionalLong.empty() : OptionalLong.of(number(parts[4])), text(parts[5]),
            text(parts[6]), text(parts[7]), number(parts[8]));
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
            for (var name : (Object[]) change[1]) path.add(text(name));
            changes.add(new Change(key(change[0]), path, text(change[2]),
                Optional.ofNullable(value(change[3])), text(change[4]), Optional.ofNullable(value(change[5]))));
        }
        var groups = new ArrayList<Preview.Group>();
        for (var item : (Object[]) parts[7]) {
            var group = (Object[]) item;
            var keys = new ArrayList<Key>();
            for (var key : (Object[]) group[1]) keys.add(key(key));
            groups.add(new Preview.Group(text(group[0]), keys));
        }
        return new Preview(text(parts[0]), number(parts[1]) != 0, text(parts[2]), changes,
            problems((Object[]) parts[4]), problems((Object[]) parts[5]), problems((Object[]) parts[6]),
            problems((Object[]) parts[8]), groups);
    }

    static RunStatus status(Object tree) {
        var parts = (Object[]) tree;
        return new RunStatus(text(parts[0]), text(parts[1]), number(parts[2]),
            Optional.ofNullable(parts[3]).map(cause -> BigipException.describe(details(cause))));
    }
}

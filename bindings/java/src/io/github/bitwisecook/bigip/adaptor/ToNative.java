// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.ArrayDeque;
import java.util.Collection;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.NativeText;

/** Values to the native library. */
final class ToNative {
    private ToNative() {}

    static Object encode(Desired desired) {
        if (desired == null) return null;
        return switch (desired) {
            case Value.Text text -> NativeText.encode(text.text(), "text");
            case Value.Number number -> number.value();
            case Value.Flag flag -> flag.value();
            case Value.Address address -> NativeText.encode(address.text(), "address");
            case Value.Endpoint endpoint -> NativeText.encode(endpoint.text(), "endpoint");
            case Value.Items items -> items.items().stream().map(ToNative::encode).toArray();
            case Pending pending -> throw new IllegalArgumentException("A pending value is not a value");
            case Desired.Null nothing -> null;
        };
    }

    static byte[][] texts(List<String> texts, String what) {
        return texts.stream().map(text -> NativeText.encode(text, what)).toArray(byte[][]::new);
    }

    /** The kind and the name of the object of a key, then those of a part of it, and so on. */
    static byte[][] key(Key key) {
        var texts = new ArrayDeque<byte[]>();
        for (Key k = key; k != null; k = k.parent().orElse(null)) {
            texts.addFirst(NativeText.encode(k.name(), "name"));
            texts.addFirst(NativeText.encode(k.kind(), "kind"));
        }
        return texts.toArray(byte[][]::new);
    }

    static byte[][][] keys(Collection<Key> keys) { return keys.stream().map(ToNative::key).toArray(byte[][][]::new); }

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
}

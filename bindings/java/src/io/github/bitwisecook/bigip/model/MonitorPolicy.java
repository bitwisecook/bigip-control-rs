// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import java.util.Arrays;
import java.util.List;
import java.util.OptionalInt;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;

/**
 * Monitors of a pool.
 *
 * @param mode how the policy uses its monitors
 * @param minimum number of monitors that must succeed in the mode {@link Mode#AT_LEAST}
 * @param monitors full paths of the monitors
 */
public record MonitorPolicy(Mode mode, OptionalInt minimum, List<String> monitors) {
    /** How a monitor policy uses its monitors. */
    public enum Mode {
        /** The text is {@code default}: the pool uses the default monitor of its nodes. */ INHERIT,
        /** The pool has no monitors. */ DISABLED,
        /** All the monitors must succeed. */ ALL_OF,
        /** A minimum number of monitors must succeed. */ AT_LEAST
    }

    /** Keeps an immutable copy of the monitors. */
    public MonitorPolicy { monitors = List.copyOf(monitors); }

    /**
     * Parses the monitor field of a pool, such as {@code min 1 of { /Common/tcp /Common/http }}. It
     * does not connect to a device.
     *
     * @param source text in BIG-IP syntax
     * @return the policy
     * @throws IllegalArgumentException if the text is not valid
     */
    public static MonitorPolicy parse(String source) {
        var numbers = new int[2];
        var monitors = Native.parse(NativeText.encode(source, "monitor policy"), numbers);
        var mode = Mode.values()[numbers[0] - 1];
        return new MonitorPolicy(mode, mode == Mode.AT_LEAST ? OptionalInt.of(numbers[1]) : OptionalInt.empty(),
            Arrays.stream(monitors).map(NativeText::decode).toList());
    }

    private static final class Native {
        static { NativeLibrary.load(); }

        /** Returns the monitors, and writes the mode and the minimum. */
        private static native byte[][] parse(byte[] source, int[] numbers);
    }
}

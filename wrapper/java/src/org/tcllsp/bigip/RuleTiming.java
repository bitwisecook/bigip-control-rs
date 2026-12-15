// SPDX-License-Identifier: MIT

package org.tcllsp.bigip;

import java.math.BigInteger;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.Optional;

/**
 * Counters from a saved rule stats response.
 *
 * @param path qualified rule path
 * @param generation configuration generation when present
 * @param events event and priority rows
 */
public record RuleTiming(String path, Optional<BigInteger> generation, List<Event> events) {
    /** Construct a timing result with an immutable event list. */
    public RuleTiming {
        events = List.copyOf(events);
    }

    /**
     * Optional counts and CPU cycles for one event and priority.
     *
     * @param event event name
     * @param priority handler priority
     * @param executions total invocations
     * @param failures failure count
     * @param aborts abort count
     * @param minCycles reported minimum CPU cycles
     * @param avgCycles reported average CPU cycles
     * @param maxCycles reported maximum CPU cycles
     */
    public record Event(String event, Optional<BigInteger> priority, Optional<BigInteger> executions,
                        Optional<BigInteger> failures, Optional<BigInteger> aborts,
                        Optional<BigInteger> minCycles, Optional<BigInteger> avgCycles,
                        Optional<BigInteger> maxCycles) {}

    /**
     * Decode the original UTF-8 stats JSON without opening a connection.
     * Counters use BigInteger to retain the full unsigned width.
     *
     * {@snippet file="BigipRuleTiming.java"}
     *
     * @param rule qualified rule path
     * @param document original UTF-8 JSON bytes
     * @return the decoded timing result
     * @throws IllegalArgumentException for an invalid rule or document
     */
    public static RuleTiming parse(String rule, byte[] document) {
        var nativeTiming = Native.parse(NativeText.encode(rule, "rule path"),
            Objects.requireNonNull(document, "rule stats document"));
        var events = new ArrayList<Event>(nativeTiming.names.length);
        for (int i = 0; i < nativeTiming.names.length; ++i) {
            long[] row = nativeTiming.counters[i];
            events.add(new Event(NativeText.decode(nativeTiming.names[i]), counter(row, 0), counter(row, 1),
                counter(row, 2), counter(row, 3), counter(row, 4), counter(row, 5), counter(row, 6)));
        }
        return new RuleTiming(rule, counter(nativeTiming.generation, 0), events);
    }

    private static Optional<BigInteger> counter(long[] row, int field) {
        return (row[0] & (1L << field)) == 0 ? Optional.empty()
            : Optional.of(new BigInteger(Long.toUnsignedString(row[field + 1])));
    }

    private record NativeTiming(long[] generation, byte[][] names, long[][] counters) {}

    private static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native NativeTiming parse(byte[] rule, byte[] document);

        private static void fail(byte[] message) {
            throw new IllegalArgumentException(message == null
                ? "Cannot decode BIG-IP rule timing" : NativeText.decode(message));
        }
    }
}

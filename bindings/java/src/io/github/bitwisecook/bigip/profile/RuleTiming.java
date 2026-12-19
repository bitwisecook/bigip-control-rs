// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.profile;

import java.math.BigInteger;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.transport.NativeExchange;

import static io.github.bitwisecook.bigip.profile.NativeStats.counter;

/**
 * Timing counters of one iRule.
 *
 * @param path full path of the iRule
 * @param generation configuration generation, if the device reported it
 * @param events one entry for each event and priority
 * @param warning warning from the device, if there is one
 */
public record RuleTiming(String path, Optional<BigInteger> generation, List<Event> events, Optional<String> warning) {
    /** Keeps an immutable copy of the events. */
    public RuleTiming {
        events = List.copyOf(events);
    }

    /**
     * Makes a result without a warning.
     *
     * @param path full path of the iRule
     * @param generation configuration generation, if the device reported it
     * @param events one entry for each event and priority
     */
    public RuleTiming(String path, Optional<BigInteger> generation, List<Event> events) {
        this(path, generation, events, Optional.empty());
    }

    /**
     * Counters of one event and priority. An empty counter is one that the device did
     * not report.
     *
     * @param event event name
     * @param priority handler priority
     * @param executions all runs
     * @param failures failed runs
     * @param aborts aborted runs
     * @param minCycles minimum CPU cycles per run
     * @param avgCycles average CPU cycles per run
     * @param maxCycles maximum CPU cycles per run
     */
    public record Event(String event, Optional<BigInteger> priority, Optional<BigInteger> executions,
                        Optional<BigInteger> failures, Optional<BigInteger> aborts,
                        Optional<BigInteger> minCycles, Optional<BigInteger> avgCycles,
                        Optional<BigInteger> maxCycles) {}

    /**
     * Decodes a saved iControl REST stats reply of an iRule. Give it the original
     * bytes, because a JSON parser can lose digits of a 64-bit count. It does not
     * connect to a device.
     *
     * {@snippet file="profile/BigipRuleTiming.java"}
     *
     * @param rule full path of the iRule
     * @param document reply in UTF-8 JSON
     * @return the counters
     * @throws IllegalArgumentException if the rule or the document is not valid
     */
    public static RuleTiming parse(String rule, byte[] document) {
        var nativeTiming = Native.parse(NativeText.encode(rule, "rule path"),
            Objects.requireNonNull(document, "rule stats document"));
        return decode(rule, nativeTiming);
    }

    /**
     * Samples the timing of a rule through a native session. Only the packages of this binding use it.
     *
     * @param session native session
     * @param rule full path of the iRule
     * @return the sample
     * @throws TimingSample.ReadException if the read fails
     */
    public static TimingSample sample(long session, String rule) throws TimingSample.ReadException {
        var result = Native.sample(session, NativeText.encode(rule, "rule path"));
        return new TimingSample(new TimingSample.Device(NativeText.decode(result.member),
            NativeText.decode(result.version), NativeText.decode(result.build)), decode(rule, result.timing));
    }

    private static RuleTiming decode(String rule, NativeTiming nativeTiming) {
        var events = new ArrayList<Event>(nativeTiming.names.length);
        for (int i = 0; i < nativeTiming.names.length; ++i) {
            long[] row = nativeTiming.counters[i];
            events.add(new Event(NativeText.decode(nativeTiming.names[i]), counter(row, 0), counter(row, 1),
                counter(row, 2), counter(row, 3), counter(row, 4), counter(row, 5), counter(row, 6)));
        }
        var warning = Optional.ofNullable(nativeTiming.warning).map(NativeText::decode);
        return new RuleTiming(rule, counter(nativeTiming.generation, 0), events, warning);
    }

    private record NativeTiming(long[] generation, byte[][] names, long[][] counters, byte[] warning) {}

    private record NativeSample(byte[] member, byte[] version, byte[] build, NativeTiming timing) {}

    private static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native NativeTiming parse(byte[] rule, byte[] document);
        private static native NativeSample sample(long session, byte[] rule) throws TimingSample.ReadException;

        private static void fail(byte[] message) {
            throw new IllegalArgumentException(message == null
                ? "Cannot decode BIG-IP rule timing" : NativeText.decode(message));
        }

        private static void failSample(int code, byte[] message) throws TimingSample.ReadException {
            var failure = switch (code) {
                case 2 -> TimingSample.Failure.DENIED;
                case 3 -> TimingSample.Failure.UNAUTHENTICATED;
                case 4 -> TimingSample.Failure.WRONG_DEVICE;
                default -> TimingSample.Failure.DRIVER_ERROR;
            };
            throw NativeExchange.explain(new TimingSample.ReadException(failure,
                message == null ? "Cannot sample BIG-IP rule timing" : NativeText.decode(message)));
        }
    }
}

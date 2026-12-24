// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.util.List;
import java.util.Objects;
import java.util.OptionalInt;
import java.util.regex.Pattern;
import java.util.stream.Collectors;
import java.util.stream.Stream;

/** The rule that tells which monitors must succeed. Two rules with the same text are equal. */
public final class MonitorRule {
    private static final Pattern MINIMUM = Pattern.compile("min\\s+(\\d+)\\s+of\\b.*", Pattern.DOTALL);

    private final String text;
    private final Links<BigipObject> monitors;

    MonitorRule(String text, Links<BigipObject> monitors) {
        this.text = text;
        this.monitors = monitors;
    }

    private static String names(Target[] monitors, String between) {
        return Stream.of(monitors).map(monitor -> monitor.ref().name()).collect(Collectors.joining(between));
    }

    /**
     * Returns the rule that every monitor must succeed.
     *
     * @param monitors monitors
     * @return the rule
     */
    public static MonitorRule all(Target... monitors) {
        if (monitors.length == 0) throw new IllegalArgumentException("A rule needs a monitor");
        return new MonitorRule(names(monitors, " and "), null);
    }

    /**
     * Returns the rule that a number of the monitors must succeed.
     *
     * @param minimum the number
     * @param monitors monitors
     * @return the rule
     */
    public static MonitorRule atLeast(int minimum, Target... monitors) {
        if (minimum < 1 || minimum > monitors.length) {
            throw new IllegalArgumentException(minimum + " of " + monitors.length + " monitors is not a rule");
        }
        return new MonitorRule("min " + minimum + " of { " + names(monitors, " ") + " }", null);
    }

    /** {@return the rule that a member uses the monitors of its pool, and a node those of the device} */
    public static MonitorRule inherited() { return new MonitorRule("default", null); }

    /**
     * Returns the monitors of a rule that a view gave.
     *
     * @return the monitors
     * @throws IllegalStateException for a rule that a program made
     */
    public Links<BigipObject> monitors() {
        if (monitors == null) throw new IllegalStateException("The rule is not from a view");
        return monitors;
    }

    /** {@return the number of monitors that must succeed, or empty if every monitor must} */
    public OptionalInt minimum() {
        var found = MINIMUM.matcher(text.strip());
        return found.matches() ? OptionalInt.of(Integer.parseInt(found.group(1))) : OptionalInt.empty();
    }

    /** {@return true if the monitors are those of the pool or of the device} */
    public boolean isInherited() { return text.equals("default"); }

    @Override
    public boolean equals(Object other) { return other instanceof MonitorRule rule && rule.text.equals(text); }

    @Override
    public int hashCode() { return Objects.hash(text); }

    /** {@return the rule as tmsh writes it, such as {@code /Common/http and /Common/tcp}} */
    @Override
    public String toString() { return text; }
}

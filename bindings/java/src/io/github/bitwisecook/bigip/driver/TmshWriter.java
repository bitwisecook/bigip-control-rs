// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.List;
import java.util.Objects;
import java.util.function.UnaryOperator;
import io.github.bitwisecook.bigip.adaptor.Providers;

/**
 * Changes a device through tmsh. {@link TmshDriver#writer(Providers)} makes it. It sends each change one
 * time. It does not read the objects before or after, and it does not save the configuration. To save
 * it, run {@link Tmsh.Verb#SAVE} with {@code sys config}. The value never changes.
 *
 * <p>After a failure, {@link io.github.bitwisecook.bigip.errors.BigipException#delivery} tells how far
 * the change came. If it is {@code maybe-delivered}, read the objects before you send another change.
 * An interrupt can also end the wait for a change that the device makes.
 *
 * <p>Only SSH accepts a command with a secret, because the process list of the device shows a command
 * of iControl REST.
 *
 * {@snippet file="driver/BigipTmshChange.java"}
 */
public final class TmshWriter {
    private final TmshDriver driver;
    private final Providers providers;
    /** Seconds, or zero for the limit of the library. */
    private final double limit;

    TmshWriter(TmshDriver driver, Providers providers) { this(driver, providers, 0); }

    private TmshWriter(TmshDriver driver, Providers providers, double limit) {
        this.driver = driver;
        this.providers = Objects.requireNonNull(providers, "providers");
        this.limit = limit;
    }

    /**
     * Returns a writer with another longest time for one change. It is 30 seconds if you do not set
     * it. Over iControl REST, a request also has the limit of its connection.
     *
     * @param limit longest time, more than zero
     * @return the new writer
     */
    public TmshWriter within(Duration limit) {
        if (limit.isZero() || limit.isNegative()) throw new IllegalArgumentException("Invalid time limit");
        return new TmshWriter(driver, providers, limit.toNanos() / 1e9);
    }

    /**
     * Runs one command.
     *
     * @param command command
     * @return the text that tmsh wrote
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the command is not valid, a secret
     *     is not available or the device did not confirm the command
     */
    public String run(Tmsh.Command command) {
        var text = command.encode();
        var query = command.encodeQuery();
        return driver.request(providers, (pointer, provided, call) -> Tmsh.Output.take(Tmsh.Native.run(pointer, provided,
            command.verb(), text, command.queryAction(), command.queryWithoutDefaults(), query, limit, call))).text();
    }

    /**
     * Runs commands in one transaction. Each one must create, modify or delete one object. If the
     * device refuses it, nothing changes.
     *
     * @param commands commands
     * @param mode only find the errors, or make the changes
     * @throws io.github.bitwisecook.bigip.errors.BigipException if a command is not valid, a secret is
     *     not available or the device did not confirm the transaction
     */
    public void transaction(List<Tmsh.Command> commands, Tmsh.Mode mode) {
        var verbs = commands.stream().mapToInt(Tmsh.Command::verb).toArray();
        var texts = commands.stream().map(Tmsh.Command::encode).toArray(byte[][][]::new);
        driver.request(providers, (pointer, provided, call) -> {
            Tmsh.Native.transaction(pointer, provided, verbs, texts, mode.code(), limit, call);
            return null;
        });
    }

    /**
     * Merges configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do not
     * send a secret over iControl REST: the process list of the device shows the text for a short time.
     *
     * @param configuration text
     * @param mode only find the errors, or make the changes
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the device did not confirm the merge
     */
    public void merge(String configuration, Tmsh.Mode mode) {
        var text = configuration.getBytes(StandardCharsets.UTF_8);
        driver.request(providers, (pointer, provided, call) -> {
            Tmsh.Native.merge(pointer, provided, text, mode.code(), limit, call);
            return null;
        });
    }

    /**
     * Changes the text of one object, as the {@code edit} command of tmsh does. A merge does not remove a
     * member of a list. Another user can change the object between the read and the merge.
     *
     * @param component component, such as {@code ltm pool}
     * @param name name or full path of the object
     * @param mode only find the errors, or make the changes
     * @param edit gets the text without the default values, and returns the new text
     * @return false if the text is the same. Then the writer sends nothing
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the read failed or the device did not
     *     confirm the merge
     */
    public boolean edit(String component, String name, Tmsh.Mode mode, UnaryOperator<String> edit) {
        var current = driver.read(Tmsh.Query.list(component).named(name).withoutDefaults(), providers).text();
        var text = edit.apply(current);
        if (text.equals(current)) return false;
        merge(text, mode);
        return true;
    }
}

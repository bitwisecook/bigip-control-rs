// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.io.IOException;
import java.lang.ref.Cleaner;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Objects;
import java.util.function.UnaryOperator;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.secret.SecretAgent;
import io.github.bitwisecook.bigip.secret.SecretException;
import io.github.bitwisecook.bigip.secret.SecretLookup;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.NativeExchange;
import io.github.bitwisecook.bigip.transport.NativeHandle;

/**
 * Connection that changes a device through tmsh. It sends each change one time. It does not read the
 * objects before or after, and it does not save the configuration. To save it, run {@link Tmsh.Verb#SAVE}
 * with {@code sys config}. The writer uses native memory, thus use it in a try-with-resources statement.
 *
 * {@snippet file="driver/BigipTmshChange.java"}
 */
public final class TmshWriter implements AutoCloseable {
    private final NativeHandle handle;
    private final Cleaner.Cleanable cleanable;
    private SecretResolver secrets;
    /** Seconds, or zero for the limit of the library. */
    private double limit;

    private TmshWriter(long pointer) {
        this.handle = new NativeHandle(pointer, Tmsh.Native::freeWriter);
        this.cleanable = NativeHandle.CLEANER.register(this, handle);
    }

    /**
     * Makes a writer that uses SSH. The connection opens at the first request.
     *
     * @param host management address or DNS name
     * @param username SSH account. Its login shell can be a shell or tmsh
     * @param password SSH password
     * @param knownHosts path of an OpenSSH known-hosts file, which must contain the host key
     * @param port SSH port, from 1 to 65535
     * @return the writer
     * @throws IOException if the library cannot make the writer
     */
    public static TmshWriter openSsh(String host, String username, String password, Path knownHosts, int port)
        throws IOException {
        if (port < 1 || port > 65535) throw new IllegalArgumentException("Invalid SSH port");
        byte[] secret = NativeText.encode(password, "password");
        try {
            return new TmshWriter(Tmsh.Native.openSsh(NativeText.encode(host, "host"),
                NativeText.encode(username, "username"), secret,
                NativeText.encode(knownHosts.toString(), "known-hosts path"), port));
        } finally {
            Arrays.fill(secret, (byte) 0);
        }
    }

    /**
     * Opens a writer that runs tmsh through iControl REST. It cannot send a secret, because the process
     * list of the device would show the value. Each request has a limit of 30 seconds.
     *
     * @param host management address or DNS name
     * @param username BIG-IP account
     * @param password account password
     * @param port HTTPS port, from 1 to 65535
     * @param verifyTls false disables the validation of the server certificate
     * @return the open writer
     * @throws IOException if the library cannot read the identity of the device
     */
    public static TmshWriter openRest(String host, String username, String password, int port, boolean verifyTls)
        throws IOException {
        if (port < 1 || port > 65535) throw new IllegalArgumentException("Invalid HTTPS port");
        byte[] secret = NativeText.encode(password, "password");
        try {
            return new TmshWriter(Tmsh.Native.openRest(NativeText.encode(host, "host"),
                NativeText.encode(username, "username"), secret, port, verifyTls));
        } finally {
            Arrays.fill(secret, (byte) 0);
        }
    }

    /**
     * Opens a writer that runs tmsh through your iControl REST exchange.
     *
     * @param exchange exchange. The caller keeps it
     * @return the open writer
     * @throws IOException if the library cannot read the identity of the device
     */
    public static TmshWriter open(Exchange exchange) throws IOException {
        return new TmshWriter(Tmsh.Native.openDriver(
            NativeExchange.share(Objects.requireNonNull(exchange, "exchange"))));
    }

    /**
     * Gives the writer the resolver for the secrets in its commands.
     * @param secrets resolver
     * @return this writer
     */
    public TmshWriter withSecrets(SecretResolver secrets) {
        synchronized (handle) {
            this.secrets = Objects.requireNonNull(secrets, "secrets");
            return this;
        }
    }

    /**
     * Sets the longest time for one change. It is 30 seconds if you do not set it. Over iControl REST, a
     * request also has the limit of its connection.
     * @param limit longest time, more than zero
     * @return this writer
     */
    public TmshWriter within(Duration limit) {
        if (limit.isZero() || limit.isNegative()) throw new IllegalArgumentException("Invalid time limit");
        synchronized (handle) {
            this.limit = limit.toNanos() / 1e9;
            return this;
        }
    }

    /** Returns the native writer for one call. */
    private long pointer() {
        if (handle.pointer == 0) throw new IllegalStateException("tmsh writer is closed");
        NativeExchange.forget();
        return handle.pointer;
    }

    /**
     * Reads through the same connection.
     * @param query what to read
     * @return the output
     * @throws IOException if the query is not valid or tmsh refuses it
     * @throws IllegalStateException if the writer is closed
     */
    public Tmsh.Output read(Tmsh.Query query) throws IOException {
        synchronized (handle) {
            return query.run(pointer(), true);
        }
    }

    /**
     * Runs one command.
     * @param command command
     * @return the text that tmsh wrote
     * @throws Tmsh.ChangeException if the command is not valid or the device did not confirm it
     * @throws SecretException if a secret is not available. Then the writer sent nothing
     * @throws IOException if another failure occurs
     * @throws IllegalStateException if the writer is closed
     */
    public String run(Tmsh.Command command) throws IOException {
        synchronized (handle) {
            var values = resolve(List.of(command));
            try {
                return Tmsh.Output.take(Tmsh.Native.run(pointer(), command.verb(), command.encode(),
                    command.queryAction(), command.queryWithoutDefaults(), command.encodeQuery(), limit, values)).text();
            } finally {
                wipe(values);
            }
        }
    }

    /**
     * Runs commands in one transaction. Each one must create, modify or delete one object.
     * @param commands commands
     * @param mode only find the errors, or make the changes
     * @throws Tmsh.ChangeException if a command is not valid or the device did not confirm the transaction.
     *     If the device refused it, nothing changed
     * @throws SecretException if a secret is not available. Then the writer sent nothing
     * @throws IOException if another failure occurs
     * @throws IllegalStateException if the writer is closed
     */
    public void transaction(List<Tmsh.Command> commands, Tmsh.Mode mode) throws IOException {
        synchronized (handle) {
            var values = resolve(commands);
            try {
                Tmsh.Native.transaction(pointer(), commands.stream().mapToInt(Tmsh.Command::verb).toArray(),
                    commands.stream().map(Tmsh.Command::encode).toArray(byte[][][]::new), mode.code(), limit, values);
            } finally {
                wipe(values);
            }
        }
    }

    /**
     * Merges configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do not
     * send a secret over iControl REST: the process list of the device shows the text for a short time.
     * @param configuration text
     * @param mode only find the errors, or make the changes
     * @throws Tmsh.ChangeException if the device did not confirm the merge
     * @throws IOException if another failure occurs
     * @throws IllegalStateException if the writer is closed
     */
    public void merge(String configuration, Tmsh.Mode mode) throws IOException {
        synchronized (handle) {
            Tmsh.Native.merge(pointer(), configuration.getBytes(StandardCharsets.UTF_8), mode.code(), limit);
        }
    }

    /**
     * Changes the text of one object, as the {@code edit} command of tmsh does. A merge does not remove a
     * member of a list. Another user can change the object between the read and the merge.
     * @param component component, such as {@code ltm pool}
     * @param name name or full path of the object
     * @param mode only find the errors, or make the changes
     * @param edit gets the text without the default values, and returns the new text
     * @return false if the text is the same. Then the writer sends nothing
     * @throws Tmsh.ChangeException if the read failed or the device did not confirm the merge
     * @throws IOException if another failure occurs
     * @throws IllegalStateException if the writer is closed
     */
    public boolean edit(String component, String name, Tmsh.Mode mode, UnaryOperator<String> edit) throws IOException {
        String current;
        try {
            current = read(Tmsh.Query.list(component).named(name).withoutDefaults()).text();
        } catch (IOException error) {
            var failure = new Tmsh.ChangeException(Tmsh.Delivery.NOT_SENT, error.getMessage());
            failure.initCause(error);
            throw failure;
        }
        var text = edit.apply(current);
        if (text.equals(current)) return false;
        merge(text, mode);
        return true;
    }

    /** Gets the value of each token one time. */
    private byte[][] resolve(List<Tmsh.Command> commands) {
        var tokens = new LinkedHashSet<SecretToken>();
        for (var command : commands) command.tokens(tokens::add);
        var parts = new ArrayList<byte[]>();
        for (var token : tokens) {
            if (secrets == null) {
                wipe(parts.toArray(byte[][]::new));
                throw new SecretException(SecretException.Reason.NO_RESOLVER,
                    token + " needs a writer with a secret resolver", null);
            }
            try (var value = SecretAgent.ask(secrets, SecretLookup.of(token), token)) {
                parts.addAll(Arrays.asList(Tmsh.token(token)));
                parts.add(value.reveal().clone());
            } catch (RuntimeException | Error failure) {
                wipe(parts.toArray(byte[][]::new));
                throw failure;
            }
        }
        return parts.toArray(byte[][]::new);
    }

    private static void wipe(byte[][] secrets) {
        for (int i = 3; i < secrets.length; i += 4) Arrays.fill(secrets[i], (byte) 0);
    }

    /** Frees the native memory. A second call has no effect. */
    @Override
    public void close() {
        synchronized (handle) {
            cleanable.clean();
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.time.Duration;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.adaptor.RawRequest;
import io.github.bitwisecook.bigip.transport.Connection;

/**
 * The tmsh driver over a connection, for reads and writes. Its options are the tmui driver, a
 * carrier of the {@code /mgmt/tm/asm} routes, and a shell for ZoneRunner.
 *
 * <pre>{@code
 * var ssh = Connection.ssh("bigip.example", "admin", Path.of("known_hosts"));
 * var tmsh = new TmshDriver(ssh).withAsm(Connection.asmShell(ssh));
 * }</pre>
 */
public final class TmshDriver extends Driver {
    private final Optional<TmuiDriver> tmui;
    private final Optional<Connection> asm;
    private final Optional<Connection> shell;

    /**
     * Makes the driver.
     *
     * @param connection connection with tmsh, such as SSH, the shell over REST or the fixture
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the connection does not carry it
     */
    public TmshDriver(Connection connection) {
        this(connection, Optional.empty(), Optional.empty(), Optional.empty(), Optional.empty());
    }

    private TmshDriver(Connection connection, Optional<TmuiDriver> tmui, Optional<Connection> asm,
                       Optional<Connection> shell, Optional<String> name) {
        super(connection, name, Native::tmsh);
        this.tmui = tmui;
        this.asm = asm;
        this.shell = shell;
        tmui.ifPresent(this::set);
        asm.ifPresent(carrier -> set(carrier, Native::setAsm));
        shell.ifPresent(device -> set(device, Native::setShell));
    }

    /**
     * Returns a copy with the tmui driver of the same device.
     *
     * @param tmui tmui driver
     * @return the new driver
     */
    public TmshDriver withTmui(TmuiDriver tmui) {
        return new TmshDriver(connection(), Optional.of(Objects.requireNonNull(tmui, "tmui")), asm, shell, name());
    }

    /**
     * Returns a copy with a carrier of the {@code /mgmt/tm/asm} routes, such as
     * {@link Connection#asmShell}.
     *
     * @param carrier carrier
     * @return the new driver
     */
    public TmshDriver withAsm(Connection carrier) {
        return new TmshDriver(connection(), tmui, Optional.of(Objects.requireNonNull(carrier, "asm")), shell, name());
    }

    /**
     * Returns a copy with a shell of the same device, for ZoneRunner.
     *
     * @param shell connection with a device shell
     * @return the new driver
     */
    public TmshDriver withShell(Connection shell) {
        return new TmshDriver(connection(), tmui, asm, Optional.of(Objects.requireNonNull(shell, "shell")), name());
    }

    /**
     * Returns a copy with another name. An authority cannot have two drivers with one name. The name
     * is the source of each fact, and the journal keeps it for a recovery.
     *
     * @param name name
     * @return the new driver
     */
    public TmshDriver withName(String name) {
        return new TmshDriver(connection(), tmui, asm, shell, Optional.of(Objects.requireNonNull(name, "name")));
    }

    /** {@return the tmui driver, if there is one} */
    public Optional<TmuiDriver> tmui() { return tmui; }

    /** {@return the carrier of the {@code /mgmt/tm/asm} routes, if there is one} */
    public Optional<Connection> asm() { return asm; }

    /** {@return the shell for ZoneRunner, if there is one} */
    public Optional<Connection> shell() { return shell; }

    /**
     * Reads any tmsh component, over a connection that needs no password from the program.
     *
     * @param query what to read
     * @return the output
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the query is not valid or tmsh
     *     refuses it
     */
    public Tmsh.Output read(Tmsh.Query query) { return read(query, Providers.inMemory()); }

    /**
     * Reads any tmsh component: its configuration, its state or its manual page.
     *
     * {@snippet file="driver/BigipTmshChange.java"}
     *
     * @param query what to read
     * @param providers credentials of the account
     * @return the output
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the query is not valid or tmsh
     *     refuses it
     */
    public Tmsh.Output read(Tmsh.Query query, Providers providers) { return request(providers, query::run); }

    /**
     * Reads one exact TCP tuple over the retained tmsh carrier.
     * A stale identity, owner or listener binding completes the future with a typed failure.
     * Cancelling the future cancels the native call. The read does not open a journal.
     * @param query client source and listener destination
     * @param expected enrolled member and software
     * @param scope checks required on both sides of the lookup
     * @param providers login credentials
     * @param timeout positive native deadline, rounded down to milliseconds
     * @return future of owned evidence
     */
    public CompletableFuture<TcpEvidence.Sample> tcpConnection(
        TcpEvidence.Tuple query, TcpEvidence.Identity expected, TcpEvidence.Scope scope,
        Providers providers, Duration timeout
    ) {
        var request = new TcpEvidence.Request(query, expected, scope);
        var connection = connection();
        return RawRequest.start(Objects.requireNonNull(providers, "providers"), timeout, (provided, call) -> {
            long pointer = connection.borrow();
            try {
                return request.read(pointer, provided, call);
            } finally {
                connection.giveBack();
            }
        });
    }

    /**
     * Verifies TLS and reads the unique native TCP row before closing the same socket.
     * The deadline covers the handshake and management reads. Cancelling the future cancels
     * the native call. The probe sends no TLS application data.
     * @param probe reviewed endpoint, TLS trust and route domain
     * @param expected enrolled member and software
     * @param scope local or floating listener with both qualified paths
     * @param providers login credentials
     * @return future of owned handshake, socket addresses and TCP evidence
     */
    public CompletableFuture<TcpEvidence.TlsListenerObservation> observeTlsListener(
        TcpEvidence.TlsProbe probe, TcpEvidence.Identity expected, TcpEvidence.Scope scope, Providers providers
    ) {
        var request = new TcpEvidence.ListenerRequest(probe, expected, scope);
        var connection = connection();
        return RawRequest.start(Objects.requireNonNull(providers, "providers"), probe.timeout(), (provided, call) -> {
            long pointer = connection.borrow();
            try {
                return request.read(pointer, provided, call);
            } finally {
                connection.giveBack();
            }
        });
    }

    /**
     * Gives a writer that changes the device, over a connection that needs no password from the
     * program.
     *
     * @return the writer
     */
    public TmshWriter writer() { return writer(Providers.inMemory()); }

    /**
     * Gives a writer that changes the device. No I/O.
     *
     * @param providers credentials of the account, and the resolver of the secrets in the commands
     * @return the writer
     */
    public TmshWriter writer(Providers providers) { return new TmshWriter(this, providers); }
}

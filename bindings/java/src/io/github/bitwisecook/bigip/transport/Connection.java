// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.nio.file.Path;
import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionStage;
import java.util.concurrent.Executor;
import java.util.function.LongUnaryOperator;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;

/**
 * The transport to one authority: HTTPS, SSH, the shell over REST, the ASM shell, a file, bytes, the
 * fixture device, or your {@link Exchange}. It holds no password: at each login it asks the
 * credentials function of {@link io.github.bitwisecook.bigip.adaptor.Providers#credentials
 * Providers.credentials}. Give it to a driver of {@link io.github.bitwisecook.bigip.driver}. A
 * driver keeps what it uses, and a cleaner frees the native memory.
 *
 * <pre>{@code
 * var https = Connection.https("bigip.example:443", "admin");
 * var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(https)),
 *     Providers.inMemory().credentials((authority, account) -> Optional.of(vault.password(account))));
 * }</pre>
 */
public final class Connection {
    private final NativeHandle handle;

    private Connection(long pointer) {
        handle = new NativeHandle(pointer, Native::free);
        NativeHandle.CLEANER.register(this, handle);
    }

    /**
     * HTTPS to a management authority, for one account. The certificate of the device must come from a
     * public certificate authority.
     *
     * @param authority authority, such as {@code bigip.example:443}
     * @param account account that logs in
     * @return the connection
     * @throws io.github.bitwisecook.bigip.errors.BigipException with the code
     *     {@code bigip.connection.authority} if the authority is not valid
     */
    public static Connection https(String authority, String account) { return https(authority, account, true); }

    /**
     * HTTPS to a management authority, for one account.
     *
     * @param authority authority, such as {@code bigip.example:443}
     * @param account account that logs in
     * @param verifyTls false only for a lab device with a certificate that you cannot verify. The
     *     connection then carries no secret.
     * @return the connection
     * @throws io.github.bitwisecook.bigip.errors.BigipException with the code
     *     {@code bigip.connection.authority} if the authority is not valid
     */
    public static Connection https(String authority, String account, boolean verifyTls) {
        return https(authority, account, verifyTls, null, null);
    }

    /**
     * HTTPS to a management authority, for one account, that trusts only your own certificate
     * authorities. The first call fails with the code {@code bigip.transport.certificate} if the
     * certificate of the device is not from them, or has another name.
     *
     * @param authority authority, such as {@code bigip.example:443}
     * @param account account that logs in
     * @param ca authorities to trust in place of the public ones
     * @return the connection
     * @throws io.github.bitwisecook.bigip.errors.BigipException with the code
     *     {@code bigip.connection.authority} if the authority is not valid, or
     *     {@code bigip.connection.ca} if there is no certificate in {@code ca}
     */
    public static Connection https(String authority, String account, CaCertificates ca) {
        return https(authority, account, true,
            ca.file == null ? null : NativeText.encode(ca.file, "certificate authority file"),
            ca.pem == null ? null : NativeText.encode(ca.pem, "certificate authorities"));
    }

    private static Connection https(String authority, String account, boolean verifyTls, byte[] caFile, byte[] caPem) {
        var place = NativeText.encode(authority, "authority");
        var user = NativeText.encode(account, "account");
        return new Connection(Native.https(place, user, verifyTls, caFile, caPem));
    }

    /**
     * SSH to an authority, for one account, with an OpenSSH known-hosts file. The first connection
     * to a new host records its key. A changed key fails.
     *
     * @param authority authority, such as {@code bigip.example} or {@code bigip.example:2222}
     * @param account account that logs in
     * @param knownHosts known-hosts file
     * @return the connection
     */
    public static Connection ssh(String authority, String account, Path knownHosts) {
        var place = NativeText.encode(authority, "authority");
        var user = NativeText.encode(account, "account");
        var hosts = NativeText.encode(knownHosts.toString(), "known-hosts file");
        return new Connection(Native.ssh(place, user, hosts));
    }

    /**
     * Select tmsh over an authenticated Bash login on a native SSH connection.
     * Give the result to a tmsh driver. This call does no I/O. The first request
     * verifies the Bash login and refuses a tmsh-only account.
     *
     * @param ssh native SSH connection
     * @return the connection for the tmsh driver
     */
    public static Connection tmshOverBash(Connection ssh) { return ssh.derive(Native::tmshOverBash); }

    /**
     * The device shell and tmsh through the iControl REST driver of an HTTPS connection.
     *
     * @param https HTTPS connection
     * @return the connection
     */
    public static Connection shellOverRest(Connection https) { return https.derive(Native::shellOverRest); }

    /**
     * The {@code /mgmt/tm/asm} routes through the device shell of a connection. Give it to
     * {@link io.github.bitwisecook.bigip.driver.TmshDriver#withAsm}.
     *
     * @param shell connection with a device shell, such as an SSH connection
     * @return the connection
     */
    public static Connection asmShell(Connection shell) { return shell.derive(Native::asmShell); }

    /**
     * A local file, such as a UCS or an SCF. It is read when a driver asks.
     *
     * @param path path of the file
     * @return the connection
     */
    public static Connection file(Path path) {
        return new Connection(Native.file(NativeText.encode(path.toString(), "path")));
    }

    /**
     * Bytes in memory, such as an archive, with a name for provenance. The connection keeps a copy.
     *
     * @param name name, such as {@code east-a.ucs}
     * @param content bytes
     * @return the connection
     */
    public static Connection bytes(String name, byte[] content) {
        var file = NativeText.encode(name, "name");
        return new Connection(Native.bytes(file, Objects.requireNonNull(content, "content")));
    }

    /**
     * The fixture device, for tests: iControl REST and tmsh. The connection shares its state.
     *
     * @param device fixture device
     * @return the connection
     */
    public static Connection fixture(FixtureDevice device) {
        long pointer = device.borrow();
        try {
            return new Connection(Native.fixture(pointer));
        } finally {
            device.giveBack();
        }
    }

    /**
     * iControl REST through your exchange, which adds the credentials itself. Each call of the
     * exchange runs on a new virtual thread, never on a thread of the core.
     *
     * @param mine exchange, which can block
     * @return the connection
     */
    public static Connection exchange(Exchange mine) { return exchange(mine, Callbacks.VIRTUAL); }

    /**
     * iControl REST through your exchange, on an executor that you give.
     *
     * @param mine exchange, which can block
     * @param executor where each call of the exchange runs
     * @return the connection
     */
    public static Connection exchange(Exchange mine, Executor executor) {
        Objects.requireNonNull(mine, "exchange");
        return asyncExchange(new AsyncExchange() {
            @Override
            public CompletionStage<RestResponse> send(RestRequest request) {
                try {
                    return CompletableFuture.completedFuture(mine.send(request));
                } catch (Exception failure) {
                    return CompletableFuture.failedFuture(failure);
                }
            }

            @Override
            public boolean verifiesTls() { return mine.verifiesTls(); }
        }, executor);
    }

    /**
     * iControl REST through your exchange that returns a stage.
     *
     * @param mine exchange
     * @param executor where each call of the exchange starts
     * @return the connection
     */
    public static Connection asyncExchange(AsyncExchange mine, Executor executor) {
        var registration = new Callbacks.ExchangeCall(mine, executor);
        return new Connection(Native.exchange(registration, mine.verifiesTls()));
    }

    /**
     * Returns a copy for another account. A driver reads the roles of the account at the first
     * qualify, and refuses what they do not permit. HTTPS and SSH log in as it.
     *
     * @param account account
     * @return the copy
     */
    public Connection withAccount(String account) {
        var user = NativeText.encode(account, "account");
        return derive(pointer -> Native.withAccount(pointer, user));
    }

    private Connection derive(LongUnaryOperator make) {
        long pointer = borrow();
        try {
            return new Connection(make.applyAsLong(pointer));
        } finally {
            giveBack();
        }
    }

    /**
     * Returns the native connection for one call. Only the packages of this binding use it. Give it
     * back with {@link #giveBack}.
     *
     * @return the native pointer
     */
    public long borrow() { return handle.borrow(); }

    /** Ends a loan of {@link #borrow}. Only the packages of this binding use it. */
    public void giveBack() { handle.returnBorrow(); }

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native long https(byte[] authority, byte[] account, boolean verifyTls, byte[] caFile,
                                         byte[] caPem);
        private static native long ssh(byte[] authority, byte[] account, byte[] knownHosts);
        private static native long tmshOverBash(long ssh);
        private static native long shellOverRest(long https);
        private static native long asmShell(long shell);
        private static native long file(byte[] path);
        private static native long bytes(byte[] name, byte[] content);
        private static native long fixture(long device);
        private static native long exchange(Object registration, boolean verifiesTls);
        private static native long withAccount(long connection, byte[] account);
        private static native void free(long connection);
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.nio.file.Path;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.secret.AsyncCredentialFunction;
import io.github.bitwisecook.bigip.secret.AsyncSecretResolver;
import io.github.bitwisecook.bigip.secret.CredentialFunction;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.transport.Callbacks;

/**
 * The providers of an adaptor: the journal of the runs, the resolver of secrets, and the
 * credentials function. The value never changes: {@link #secrets} and {@link #credentials} give new
 * providers.
 *
 * <pre>{@code
 * var providers = Providers.journal(Path.of("runs"))
 *     .secrets(lookup -> Optional.of(vault.get(lookup)))
 *     .credentials((authority, account) -> Optional.of(vault.password(authority, account)));
 * }</pre>
 */
public final class Providers {
    private final Optional<Path> journal;
    private final Optional<Callbacks.Resolver> secrets;
    private final Optional<Callbacks.Credentials> credentials;

    private Providers(Optional<Path> journal, Optional<Callbacks.Resolver> secrets,
                      Optional<Callbacks.Credentials> credentials) {
        this.journal = journal;
        this.secrets = secrets;
        this.credentials = credentials;
    }

    /** {@return a journal in memory, which ends with the process} */
    public static Providers inMemory() { return new Providers(Optional.empty(), Optional.empty(), Optional.empty()); }

    /**
     * Returns a durable journal in a directory. {@link Adaptor#recover} continues its runs in a new
     * process.
     *
     * @param directory directory of the journal
     * @return the providers
     */
    public static Providers journal(Path directory) {
        return new Providers(Optional.of(directory), Optional.empty(), Optional.empty());
    }

    /**
     * Gives the providers a resolver. The driver gets each value from it just before the send.
     * Each call runs on a new virtual thread.
     *
     * @param resolver resolver, which can block
     * @return new providers
     */
    public Providers secrets(SecretResolver resolver) { return secrets(resolver, Callbacks.VIRTUAL); }

    /**
     * Gives the providers a resolver that runs on an executor that you give.
     *
     * @param resolver resolver, which can block
     * @param executor where each call of the resolver runs
     * @return new providers
     */
    public Providers secrets(SecretResolver resolver, Executor executor) {
        Objects.requireNonNull(resolver, "resolver");
        return asyncSecrets(lookup -> {
            try {
                return CompletableFuture.completedFuture(resolver.resolve(lookup));
            } catch (Exception failure) {
                return CompletableFuture.failedFuture(failure);
            }
        }, executor);
    }

    /**
     * Gives the providers a resolver that returns a stage.
     *
     * @param resolver resolver
     * @param executor where each call of the resolver starts
     * @return new providers
     */
    public Providers asyncSecrets(AsyncSecretResolver resolver, Executor executor) {
        return new Providers(journal, Optional.of(new Callbacks.Resolver(resolver, executor)), credentials);
    }

    /**
     * Gives the providers the credentials function. A driver asks it for the password of an account
     * at each login, so a rotation needs no new connection. Each call runs on a new virtual thread.
     *
     * @param function credentials function, which can block
     * @return new providers
     */
    public Providers credentials(CredentialFunction function) { return credentials(function, Callbacks.VIRTUAL); }

    /**
     * Gives the providers the credentials function, which runs on an executor that you give.
     *
     * @param function credentials function, which can block
     * @param executor where each call of the function runs
     * @return new providers
     */
    public Providers credentials(CredentialFunction function, Executor executor) {
        Objects.requireNonNull(function, "credentials function");
        return asyncCredentials((authority, account) -> {
            try {
                return CompletableFuture.completedFuture(function.password(authority, account));
            } catch (Exception failure) {
                return CompletableFuture.failedFuture(failure);
            }
        }, executor);
    }

    /**
     * Gives the providers the credentials function that returns a stage.
     *
     * @param function credentials function
     * @param executor where each call of the function starts
     * @return new providers
     */
    public Providers asyncCredentials(AsyncCredentialFunction function, Executor executor) {
        return new Providers(journal, secrets, Optional.of(new Callbacks.Credentials(function, executor)));
    }

    /** Makes the native providers, which the caller frees. */
    long open() {
        return fill(journal.isPresent()
            ? Native.providersJournal(NativeText.encode(journal.get().toString(), "directory"))
            : Native.providersInMemory());
    }

    /** Makes the native providers of a raw request, which has no run. */
    long openWithoutJournal() { return fill(Native.providersInMemory()); }

    private long fill(long pointer) {
        try {
            secrets.ifPresent(resolver -> Native.providersSetSecrets(pointer, resolver));
            credentials.ifPresent(function -> Native.providersSetCredentials(pointer, function));
            return pointer;
        } catch (RuntimeException | Error failure) {
            Native.providersFree(pointer);
            throw failure;
        }
    }
}

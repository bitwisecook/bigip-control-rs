// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.nio.file.Path;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.secret.AsyncSecretResolver;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.transport.Callbacks;

/**
 * The providers of an adaptor: the journal of the runs, and the resolver of secrets. The value
 * never changes: {@link #secrets} gives new providers.
 *
 * <pre>{@code
 * var providers = Providers.journal(Path.of("runs")).secrets(lookup -> Optional.of(vault.get(lookup)));
 * }</pre>
 */
public final class Providers {
    private final Optional<Path> journal;
    private final Optional<Callbacks.Resolver> secrets;

    private Providers(Optional<Path> journal, Optional<Callbacks.Resolver> secrets) {
        this.journal = journal;
        this.secrets = secrets;
    }

    /** {@return a journal in memory, which ends with the process} */
    public static Providers inMemory() { return new Providers(Optional.empty(), Optional.empty()); }

    /**
     * Returns a durable journal in a directory. {@link Adaptor#recover} continues its runs in a new
     * process.
     *
     * @param directory directory of the journal
     * @return the providers
     */
    public static Providers journal(Path directory) {
        return new Providers(Optional.of(directory), Optional.empty());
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
        return new Providers(journal, Optional.of(new Callbacks.Resolver(resolver, executor)));
    }

    /** Makes the native providers, which the caller frees. */
    long open() {
        long pointer = journal.isPresent()
            ? Front.Native.providersJournal(NativeText.encode(journal.get().toString(), "directory"))
            : Front.Native.providersInMemory();
        try {
            secrets.ifPresent(resolver -> Front.Native.providersSetSecrets(pointer, resolver));
            return pointer;
        } catch (RuntimeException | Error failure) {
            Front.Native.providersFree(pointer);
            throw failure;
        }
    }
}

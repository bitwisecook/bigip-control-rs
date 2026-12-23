// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.util.Arrays;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.Objects;
import java.util.Optional;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionStage;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.secret.AsyncCredentialFunction;
import io.github.bitwisecook.bigip.secret.AsyncSecretResolver;
import io.github.bitwisecook.bigip.secret.SecretLookup;

/**
 * Calls an exchange, a resolver or a credentials function of the program for the native library of
 * the front door. Only the packages of this binding use it.
 *
 * <p>The native thread that asks is attached to the JVM only for the call. It gives the work to the
 * {@link Executor} of the registration, and waits. Thus the code of the program never runs on a
 * thread of the core. Each exception stops at this class: the native library gets "no answer".
 *
 * <p>The native library calls an exchange on a thread of its own, and tells nothing about the native
 * call that the exchange serves. Thus an exception of a callback is the cause of the failure of a
 * native call only while that call is the one native call in progress.
 */
public final class Callbacks {
    /** The default executor: a new virtual thread for each task. */
    public static final Executor VIRTUAL = task -> Thread.ofVirtual().name("bigip-callback").start(task);

    /** The native calls in progress. */
    private static final Set<Cause> CALLS = new LinkedHashSet<>();

    private Callbacks() {}

    /**
     * An exchange and its executor.
     *
     * @param exchange exchange of the program
     * @param executor where the exchange runs
     */
    public record ExchangeCall(AsyncExchange exchange, Executor executor) {
        /** Makes sure that no field is null. */
        public ExchangeCall {
            Objects.requireNonNull(exchange, "exchange");
            Objects.requireNonNull(executor, "executor");
        }
    }

    /**
     * A credentials function and its executor.
     *
     * @param function credentials function of the program
     * @param executor where the function runs
     */
    public record Credentials(AsyncCredentialFunction function, Executor executor) {
        /** Makes sure that no field is null. */
        public Credentials {
            Objects.requireNonNull(function, "credentials function");
            Objects.requireNonNull(executor, "executor");
        }
    }

    /**
     * A resolver and its executor.
     *
     * @param resolver resolver of the program
     * @param executor where the resolver runs
     */
    public record Resolver(AsyncSecretResolver resolver, Executor executor) {
        /** Makes sure that no field is null. */
        public Resolver {
            Objects.requireNonNull(resolver, "resolver");
            Objects.requireNonNull(executor, "executor");
        }
    }

    /** What a callback threw during one native call. */
    public static final class Cause {
        private Throwable thrown;

        private Cause() {}
    }

    /**
     * Starts a native call.
     *
     * @return the record of what a callback throws during the call
     */
    public static Cause enter() {
        var cause = new Cause();
        synchronized (CALLS) {
            CALLS.add(cause);
        }
        return cause;
    }

    /**
     * Ends a native call, and adds what a callback threw during it to its exception.
     *
     * @param <T> type of the exception
     * @param cause record of {@link #enter}
     * @param error exception of the native call, or null
     * @return the same exception
     */
    public static <T extends Throwable> T leave(Cause cause, T error) {
        Throwable thrown;
        synchronized (CALLS) {
            CALLS.remove(cause);
            thrown = cause.thrown;
        }
        if (error != null && thrown != null && error.getCause() == null && thrown != error) {
            try {
                error.initCause(thrown);
            } catch (IllegalStateException alreadySet) {
                error.addSuppressed(thrown);
            }
        }
        return error;
    }

    /** Runs the work on the executor, and waits on this thread for its stage. */
    private static <T> T await(Executor executor, java.util.function.Supplier<CompletionStage<T>> work)
        throws InterruptedException, ExecutionException {
        var result = new CompletableFuture<T>();
        executor.execute(() -> {
            try {
                Objects.requireNonNull(work.get(), "the callback returned no stage").whenComplete((value, failure) -> {
                    if (failure != null) result.completeExceptionally(failure);
                    else result.complete(value);
                });
            } catch (Throwable thrown) {
                result.completeExceptionally(thrown);
            }
        });
        return result.get();
    }

    private static void record(Throwable thrown) {
        if (thrown instanceof InterruptedException) Thread.currentThread().interrupt();
        var cause = thrown instanceof ExecutionException && thrown.getCause() != null ? thrown.getCause() : thrown;
        synchronized (CALLS) {
            if (CALLS.size() == 1) CALLS.iterator().next().thrown = cause;
        }
    }

    /** The native library calls this for one request. Returns false if there is no response. */
    private static boolean send(Object registration, long answer, byte[][] parts) {
        try {
            var request = new RestRequest(parts);
            var call = (ExchangeCall) registration;
            var response = Objects.requireNonNull(await(call.executor(), () -> call.exchange().send(request)),
                "The exchange returned null");
            var headers = response.headers().stream()
                .flatMap(header -> Arrays.stream(new byte[][] {NativeText.encode(header.name(), "header"), header.value()}))
                .toArray(byte[][]::new);
            if (Native.answer(answer, response.status(), headers, response.body())) return true;
            throw new IllegalArgumentException("The response of the exchange has an invalid status or header");
        } catch (Throwable thrown) { // nothing can pass through the native library
            record(thrown);
            return false;
        } finally {
            Arrays.fill(parts[2], (byte) 0);
        }
    }

    /**
     * The native library calls this for one secret. Returns null if the resolver cannot answer, an
     * empty array if it does not have the secret, or an array with the value.
     */
    private static byte[][] resolve(Object registration, byte[][] parts) {
        try {
            var resolver = (Resolver) registration;
            var settings = new HashMap<String, String>();
            for (int i = 5; i + 1 < parts.length; i += 2) settings.put(text(parts[i]), text(parts[i + 1]));
            var lookup = new SecretLookup(text(parts[2]), text(parts[0]),
                Optional.ofNullable(parts[3]).map(NativeText::decode), text(parts[1]), settings, text(parts[4]));
            var found = await(resolver.executor(), () -> resolver.resolver().resolve(lookup));
            if (found == null || found.isEmpty()) return new byte[0][];
            try (var value = found.get()) {
                return new byte[][] {value.reveal().clone()};
            }
        } catch (Throwable thrown) { // nothing can pass through the native library
            record(thrown);
            return null;
        }
    }

    /**
     * The native library calls this for the password of an account at a login. Returns null if the
     * function cannot answer or does not have it, or an array with the value.
     */
    private static byte[][] credentials(Object registration, byte[] authority, byte[] account) {
        try {
            var credentials = (Credentials) registration;
            var found = await(credentials.executor(),
                () -> credentials.function().password(text(authority), text(account)));
            if (found == null || found.isEmpty()) return null;
            try (var value = found.get()) {
                return new byte[][] {value.reveal().clone()};
            }
        } catch (Throwable thrown) { // nothing can pass through the native library
            record(thrown);
            return null;
        }
    }

    private static String text(byte[] bytes) { return bytes == null ? "" : NativeText.decode(bytes); }

    private static final class Native {
        static { NativeLibrary.load(); }

        /** Gives a response to the native library. Returns false if the status or a header is not valid. */
        private static native boolean answer(long answer, int status, byte[][] headers, byte[] body);
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.util.Arrays;
import java.util.HashMap;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionStage;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.secret.AsyncSecretResolver;
import io.github.bitwisecook.bigip.secret.SecretLookup;

/**
 * Calls a driver or a resolver of the program for the native library of the front door. Only the
 * packages of this binding use it.
 *
 * <p>The native thread that asks is attached to the JVM only for the call. It gives the work to the
 * {@link Executor} of the registration, and waits. Thus the code of the program never runs on a
 * thread of the core. Each exception stops at this class: the native library gets "no answer".
 */
public final class Callbacks {
    /** The default executor: a new virtual thread for each task. */
    public static final Executor VIRTUAL = task -> Thread.ofVirtual().name("bigip-callback").start(task);

    /** What a callback threw in the native call of this thread. */
    private static final ThreadLocal<Throwable> THROWN = new ThreadLocal<>();

    private Callbacks() {}

    /**
     * A driver and its executor.
     *
     * @param driver driver of the program
     * @param executor where the driver runs
     */
    public record Driver(AsyncRestDriver driver, Executor executor) {
        /** Makes sure that no field is null. */
        public Driver {
            Objects.requireNonNull(driver, "driver");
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

    /** Starts a native call: the exception of an earlier call is not the cause of a new one. */
    public static void forget() { THROWN.remove(); }

    /**
     * Adds what a callback threw in this thread to the exception of the native call.
     *
     * @param <T> type of the exception
     * @param error exception of the native call
     * @return the same exception
     */
    public static <T extends Throwable> T explain(T error) {
        var cause = THROWN.get();
        forget();
        if (cause != null && error.getCause() == null && cause != error) {
            try {
                error.initCause(cause);
            } catch (IllegalStateException alreadySet) {
                error.addSuppressed(cause);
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
        THROWN.set(thrown instanceof ExecutionException && thrown.getCause() != null ? thrown.getCause() : thrown);
    }

    /** The native library calls this for one request. Returns false if there is no response. */
    private static boolean send(Object registration, long message, long answer, byte[][] parts) {
        var request = new RestRequest(parts, message, answer);
        try {
            var driver = (Driver) registration;
            var response = Objects.requireNonNull(await(driver.executor(), () -> driver.driver().send(request)),
                "The driver returned null");
            if (response == RestResponse.ANSWERED) return true;
            var headers = response.headers().stream()
                .flatMap(header -> Arrays.stream(new byte[][] {NativeText.encode(header.name(), "header"), header.value()}))
                .toArray(byte[][]::new);
            if (Native.answer(answer, response.status(), headers, response.body())) return true;
            throw new IllegalArgumentException("The response of the driver has an invalid status or header");
        } catch (Throwable thrown) { // nothing can pass through the native library
            record(thrown);
            return false;
        } finally {
            request.end();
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

    private static String text(byte[] bytes) { return bytes == null ? "" : NativeText.decode(bytes); }

    private static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        /** Gives a response to the native library. Returns false if the status or a header is not valid. */
        private static native boolean answer(long answer, int status, byte[][] headers, byte[] body);
    }
}

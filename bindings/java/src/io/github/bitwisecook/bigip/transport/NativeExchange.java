// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.io.IOException;
import java.util.Arrays;
import java.util.Objects;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.secret.SecretAgent;
import io.github.bitwisecook.bigip.secret.SecretException.Reason;
import io.github.bitwisecook.bigip.secret.SecretException;
import io.github.bitwisecook.bigip.secret.SecretLookup;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.secret.SecretState;
import io.github.bitwisecook.bigip.secret.SecretToken;

/** Connects an {@link Exchange} to the native library, and writes secrets through it. */
public final class NativeExchange implements SessionWriter {
    /** What the exchange threw in the native call of this thread. */
    private static final ThreadLocal<Throwable> THROWN = new ThreadLocal<>();

    private final Exchange exchange;
    private final SecretResolver secrets;

    /**
     * Writes secrets through the exchange, with the values of the resolver. Only the packages of this binding use it.
     *
     * @param exchange exchange that sends the requests
     * @param secrets resolver that has the values
     */
    public NativeExchange(Exchange exchange, SecretResolver secrets) {
        this.exchange = exchange;
        this.secrets = secrets;
    }

    /**
     * Returns a native session that reads through the exchange. Only the packages of this binding use it.
     *
     * @param exchange exchange that sends the requests
     * @return the native session, which its user must free
     * @throws IOException if the library cannot make the session
     */
    public static long open(Exchange exchange) throws IOException {
        forget();
        return Native.open(exchange);
    }

    /**
     * Returns a native exchange, which its user must free. Only the packages of this binding use it.
     *
     * @param exchange exchange that sends the requests
     * @return the native exchange
     * @throws IOException if the library cannot make the exchange
     */
    public static long share(Exchange exchange) throws IOException {
        forget();
        return Native.share(exchange);
    }

    /**
     * Starts a native call. The exception of an earlier call is not the cause of a new one.
     * Only the packages of this binding use it.
     */
    public static void forget() { THROWN.remove(); }

    /**
     * Adds what the exchange threw to the exception of the native call. Only the packages of this binding use it.
     *
     * @param <T> type of the exception
     * @param error exception of the native call
     * @return the same exception
     */
    public static <T extends Throwable> T explain(T error) {
        var cause = cause();
        if (cause != null) error.initCause(cause);
        return error;
    }

    private static Throwable cause() {
        var cause = THROWN.get();
        forget();
        return cause;
    }

    @Override
    public SecretState write(String component, String object, String field, SecretToken token) throws IOException {
        byte[][] request = {
            NativeText.encode(component, "component"), NativeText.encode(object, "object path"),
            NativeText.encode(field, "field"), NativeText.encode(token.secret(), "secret"),
            token.source().map(source -> NativeText.encode(source, "source")).orElse(null),
            token.version().map(version -> NativeText.encode(version, "version")).orElse(null),
        };
        try (var value = SecretAgent.ask(secrets, SecretLookup.of(token), token)) {
            forget();
            return Native.writeSecret(exchange, request, value.reveal()) ? SecretState.ENCRYPTED : SecretState.NOT_SHOWN;
        }
    }

    /** Does nothing. The caller owns the exchange. */
    @Override
    public void close() {}

    private static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native long open(Exchange exchange) throws IOException;
        private static native long share(Exchange exchange) throws IOException;

        /** Returns true if the device shows encrypted text. */
        private static native boolean writeSecret(Exchange exchange, byte[][] request, byte[] value) throws IOException;

        /** Gives a response to the native library. Returns false if the status or a header is not valid. */
        private static native boolean answer(long answer, int status, byte[][] headers, byte[] body);

        /** Receives a request from the native library. Returns false if there is no response. */
        private static boolean send(Exchange exchange, long answer, byte[][] request) {
            try {
                var response = Objects.requireNonNull(exchange.send(new RestRequest(request)), "The exchange returned null");
                var headers = response.headers().stream()
                    .flatMap(header -> Arrays.stream(new byte[][] {NativeText.encode(header.name(), "header"), header.value()}))
                    .toArray(byte[][]::new);
                if (answer(answer, response.status(), headers, response.body())) return true;
                throw new IllegalArgumentException("The response of the exchange has an invalid status or header");
            } catch (Throwable thrown) { // nothing can pass through the native library
                if (thrown instanceof InterruptedException) Thread.currentThread().interrupt();
                THROWN.set(thrown);
                return false;
            } finally {
                Arrays.fill(request[2], (byte) 0);
            }
        }

        private static void fail(byte[] message) throws IOException {
            throw explain(new IOException(message == null ? "BIG-IP exchange operation failed" : NativeText.decode(message)));
        }

        private static void refuse(byte[] reason, byte[] message) {
            throw new SecretException(Reason.named(NativeText.decode(reason)),
                message == null ? "Cannot write the secret" : NativeText.decode(message), cause());
        }
    }
}

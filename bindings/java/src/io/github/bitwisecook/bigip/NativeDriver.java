// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;
import java.util.Arrays;
import java.util.Objects;
import io.github.bitwisecook.bigip.SecretException.Reason;

/** Connects a {@link RestDriver} to the native library, and writes secrets through it. */
final class NativeDriver implements ReadSession.Writer {
    /** What the driver threw in the native call of this thread. */
    private static final ThreadLocal<Throwable> THROWN = new ThreadLocal<>();

    private final RestDriver driver;
    private final SecretResolver secrets;

    NativeDriver(RestDriver driver, SecretResolver secrets) {
        this.driver = driver;
        this.secrets = secrets;
    }

    static long open(RestDriver driver) throws IOException {
        forget();
        return Native.open(driver);
    }

    /** Returns a native driver, which its user must free. */
    static long share(RestDriver driver) throws IOException {
        forget();
        return Native.share(driver);
    }

    /** Starts a native call. The exception of an earlier call is not the cause of a new one. */
    static void forget() { THROWN.remove(); }

    /** Adds what the driver threw to the exception of the native call. */
    static <T extends Throwable> T explain(T error) {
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
            return Native.writeSecret(driver, request, value.reveal()) ? SecretState.ENCRYPTED : SecretState.NOT_SHOWN;
        }
    }

    /** Does nothing. The caller owns the driver. */
    @Override
    public void close() {}

    private static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native long open(RestDriver driver) throws IOException;
        private static native long share(RestDriver driver) throws IOException;

        /** Returns true if the device shows encrypted text. */
        private static native boolean writeSecret(RestDriver driver, byte[][] request, byte[] value) throws IOException;

        /** Gives a response to the native library. Returns false if the status or a header is not valid. */
        private static native boolean answer(long answer, int status, byte[][] headers, byte[] body);

        /** Receives a request from the native library. Returns false if there is no response. */
        private static boolean send(RestDriver driver, long answer, byte[][] request) {
            try {
                var response = Objects.requireNonNull(driver.send(new RestRequest(request)), "The driver returned null");
                var headers = response.headers().stream()
                    .flatMap(header -> Arrays.stream(new byte[][] {NativeText.encode(header.name(), "header"), header.value()}))
                    .toArray(byte[][]::new);
                if (answer(answer, response.status(), headers, response.body())) return true;
                throw new IllegalArgumentException("The response of the driver has an invalid status or header");
            } catch (Throwable thrown) { // nothing can pass through the native library
                if (thrown instanceof InterruptedException) Thread.currentThread().interrupt();
                THROWN.set(thrown);
                return false;
            } finally {
                Arrays.fill(request[2], (byte) 0);
            }
        }

        private static void fail(byte[] message) throws IOException {
            throw explain(new IOException(message == null ? "BIG-IP driver operation failed" : NativeText.decode(message)));
        }

        private static void refuse(byte[] reason, byte[] message) {
            throw new SecretException(Reason.named(NativeText.decode(reason)),
                message == null ? "Cannot write the secret" : NativeText.decode(message), cause());
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

/**
 * Runs version 1 JSON requests that require no device. The native library runs each request
 * in the calling JVM and returns a reply with a result or a protocol error.
 *
 * <p>To read or change a connected device, open an
 * {@link io.github.bitwisecook.bigip.adaptor.Adaptor} with a driver.
 */
public final class Client {
    // One byte over the protocol limit is enough for the native size error.
    private static final int REQUEST_PREFIX_BYTES = 16 * 1024 * 1024 + 1;

    /** Creates a client that loads the native library on its first call. */
    public Client() {}

    /**
     * Runs one JSON request in UTF-8. See {@link #run(byte[]...)} for byte limits and interruption.
     *
     * @param request JSON request for protocol version 1
     * @return the JSON reply with one final newline
     * @throws IOException if the native call fails or the reply exceeds 64 MiB
     * @throws InterruptedException if the thread is interrupted before or after native dispatch
     */
    public String invoke(String request) throws IOException, InterruptedException {
        byte[] bytes = request.getBytes(StandardCharsets.UTF_8);
        try {
            return invokeNative(bytes);
        } finally {
            Arrays.fill(bytes, (byte) 0);
        }
    }

    /**
     * Runs the request formed by the byte parts. The request limit is 16 MiB. The native
     * protocol returns an error reply for oversized or malformed requests. This call does
     * not modify the caller's byte arrays.
     *
     * <p>Interruption is checked before the native call and when it returns. An interrupt
     * during native execution does not end that execution.
     *
     * @param parts parts of one request in order, encoded as UTF-8
     * @return the JSON reply with one final newline
     * @throws IOException if the native call fails or the reply exceeds 64 MiB
     * @throws InterruptedException if the thread is interrupted before or after native dispatch
     */
    public String run(byte[]... parts) throws IOException, InterruptedException {
        int length = 0;
        for (byte[] part : parts) {
            length += Math.min(part.length, REQUEST_PREFIX_BYTES - length);
        }
        byte[] request = new byte[length];
        try {
            int offset = 0;
            for (byte[] part : parts) {
                int count = Math.min(part.length, length - offset);
                System.arraycopy(part, 0, request, offset, count);
                offset += count;
            }
            return invokeNative(request);
        } finally {
            Arrays.fill(request, (byte) 0);
        }
    }

    private static String invokeNative(byte[] request) throws IOException, InterruptedException {
        checkInterrupted();
        final byte[] reply;
        try {
            reply = Native.invoke(request);
        } catch (LinkageError failure) {
            throw new IOException("Cannot load the BIG-IP native client", failure);
        }
        try {
            checkInterrupted();
            return new String(reply, StandardCharsets.UTF_8) + '\n';
        } finally {
            Arrays.fill(reply, (byte) 0);
        }
    }

    /**
     * Runs one request that does no I/O, without a check for an interrupt. Only the packages of this
     * binding use it.
     *
     * @param request JSON request for protocol version 1
     * @return the JSON reply
     */
    public static String offline(String request) {
        byte[] bytes = request.getBytes(StandardCharsets.UTF_8);
        try {
            return new String(Native.invoke(bytes), StandardCharsets.UTF_8);
        } catch (IOException failure) {
            throw new java.io.UncheckedIOException(failure);
        } finally {
            Arrays.fill(bytes, (byte) 0);
        }
    }

    private static void checkInterrupted() throws InterruptedException {
        if (Thread.interrupted()) {
            throw new InterruptedException("BIG-IP native client wait interrupted");
        }
    }

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native byte[] invoke(byte[] request) throws IOException;
    }
}

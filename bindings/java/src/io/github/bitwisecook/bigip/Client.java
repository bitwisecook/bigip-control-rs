// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Objects;

/**
 * Runs requests of the binding protocol in the bigip-control-bridge program. Each call
 * starts one process.
 */
public final class Client {
    private static final long MAX_RESPONSE_BYTES = 64L * 1024 * 1024;
    private final String executable;

    /**
     * Selects the bridge program.
     *
     * @param executable path of bigip-control-bridge, or its name on PATH
     */
    public Client(String executable) {
        this.executable = Objects.requireNonNull(executable);
    }

    /**
     * Runs one request and waits for the reply. The limit for a request is 16 MiB,
     * and the limit for a reply is 64 MiB.
     *
     * @param request JSON request for protocol version 1
     * @return the JSON reply, which contains the error if the bridge rejected the
     *     operation
     * @throws IOException if the process fails or the reply is too large
     * @throws InterruptedException if another thread interrupts the wait
     */
    public String invoke(String request) throws IOException, InterruptedException {
        return run(request.getBytes(StandardCharsets.UTF_8));
    }

    /**
     * Runs the request that the parts make. A part can have a secret, so it does not go in a file.
     *
     * @param parts parts of one JSON request, in order
     * @return the JSON reply
     * @throws IOException if the process fails or the reply is too large
     * @throws InterruptedException if another thread interrupts the wait
     */
    public String run(byte[]... parts) throws IOException, InterruptedException {
        Path output = Files.createTempFile("bigip-response-", ".json");
        try {
            Process child = new ProcessBuilder(executable, "binding")
                .redirectOutput(output.toFile())
                .redirectError(ProcessBuilder.Redirect.INHERIT)
                .start();
            try {
                try (var input = child.getOutputStream()) {
                    for (var part : parts) input.write(part);
                } catch (IOException closed) {
                    // The bridge does not read all of a request that is too large. Its reply has the error.
                }
                if (child.waitFor() != 0) throw new IOException("bigip-control-bridge binding failed");
                if (Files.size(output) > MAX_RESPONSE_BYTES) throw new IOException("BIG-IP response is too large");
                return Files.readString(output, StandardCharsets.UTF_8);
            } finally {
                if (child.isAlive()) child.destroyForcibly();
            }
        } finally {
            Files.deleteIfExists(output);
        }
    }
}

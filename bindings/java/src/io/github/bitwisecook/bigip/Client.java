// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Objects;

/** Offline BIG-IP API over the installed bigip-control-bridge executable. */
public final class Client {
    private static final long MAX_RESPONSE_BYTES = 64L * 1024 * 1024;
    private final String executable;

    /**
     * Create a client using the caller's executable.
     *
     * @param executable path to bigip-control-bridge or a program name on PATH
     */
    public Client(String executable) {
        this.executable = Objects.requireNonNull(executable);
    }

    /**
     * Execute one version 1 request.
     *
     * @param request UTF-8 JSON request encoded as a Java string
     * @return JSON response envelope, including any operation rejection
     * @throws IOException if the process or output fails
     * @throws InterruptedException if the caller interrupts the wait
     */
    public String invoke(String request) throws IOException, InterruptedException {
        Path input = Files.createTempFile("bigip-request-", ".json");
        try {
            Path output = Files.createTempFile("bigip-response-", ".json");
            try {
                Files.writeString(input, request, StandardCharsets.UTF_8);
                Process child = new ProcessBuilder(executable, "binding")
                    .redirectInput(input.toFile())
                    .redirectOutput(output.toFile())
                    .redirectError(ProcessBuilder.Redirect.INHERIT)
                    .start();
                try {
                    if (child.waitFor() != 0) throw new IOException("bigip-control-bridge binding failed");
                    if (Files.size(output) > MAX_RESPONSE_BYTES) throw new IOException("BIG-IP response is too large");
                    return Files.readString(output, StandardCharsets.UTF_8);
                } finally {
                    if (child.isAlive()) child.destroyForcibly();
                }
            } finally {
                Files.deleteIfExists(output);
            }
        } finally {
            Files.deleteIfExists(input);
        }
    }
}

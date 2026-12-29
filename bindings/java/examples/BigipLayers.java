// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import io.github.bitwisecook.bigip.Client;

/**
 * Runs local requests through the native library. Give the example one JSON request file per argument.
 */
public final class BigipLayers {
    public static void main(String[] paths) throws Exception {
        var client = new Client();
        for (String path : paths) {
            // Read one request. The reply is one line of JSON, with a result or with an error.
            String request = Files.readString(Path.of(path), StandardCharsets.UTF_8);
            System.out.print(client.invoke(request));
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import io.github.bitwisecook.bigip.Client;

/**
 * Sends requests to the program bigip-control-bridge, and shows each reply. Give it the paths of
 * files with one JSON request each. The program does not use the native library.
 */
public final class BigipLayers {
    public static void main(String[] paths) throws Exception {
        // Make a client for the bridge. The bridge must be on PATH.
        var client = new Client("bigip-control-bridge");
        for (String path : paths) {
            // Read one request. The reply is one line of JSON, with a result or with an error.
            String request = Files.readString(Path.of(path), StandardCharsets.UTF_8);
            System.out.print(client.invoke(request));
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import io.github.bitwisecook.bigip.Client;

public final class BigipLayers {
    public static void main(String[] paths) throws Exception {
        var client = new Client("bigip-control-bridge");
        for (String path : paths) {
            String request = Files.readString(Path.of(path), StandardCharsets.UTF_8);
            System.out.print(client.invoke(request));
        }
    }
}

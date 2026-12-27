// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.Client;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

public final class ClientTest {
    private static final String REQUEST =
        "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}";

    @SuppressWarnings("deprecation")
    public static void main(String[] args) throws Exception {
        var client = new Client();
        String expected = client.invoke(REQUEST);
        assert expected.contains("\"result\":") && expected.contains("/Common/tcp") : expected;
        assert expected.endsWith("\n") && expected.indexOf('\n') == expected.length() - 1;
        assert new Client("bigip-control-bridge").invoke(REQUEST).equals(expected);
        try {
            new Client("/unused/custom-executable");
            throw new AssertionError("custom executable accepted");
        } catch (IllegalArgumentException accepted) {}

        byte[] bytes = REQUEST.getBytes(StandardCharsets.UTF_8);
        String unicode = "{\"version\":1,\"operation\":\"café\",\"input\":null}";
        byte[] unicodeBytes = unicode.getBytes(StandardCharsets.UTF_8);
        int split = unicode.substring(0, unicode.indexOf('é')).getBytes(StandardCharsets.UTF_8).length + 1;
        byte[] left = Arrays.copyOf(unicodeBytes, split);
        byte[] right = Arrays.copyOfRange(unicodeBytes, split, unicodeBytes.length);
        String unicodeReply = client.run(left, right);
        assert unicodeReply.contains("bigip.protocol.operation") && unicodeReply.contains("café") : unicodeReply;
        assert Arrays.equals(left, Arrays.copyOf(unicodeBytes, split));
        assert Arrays.equals(right, Arrays.copyOfRange(unicodeBytes, split, unicodeBytes.length));

        String embeddedNul = client.run(bytes, new byte[] {0});
        String invalidUtf8 = client.run(new byte[] {(byte) 0xff});
        String empty = client.run();
        for (String invalid : new String[] {embeddedNul, invalidUtf8, empty}) {
            assert invalid.contains("\"error\":") && invalid.contains("bigip.protocol.invalid-request") : invalid;
        }

        byte[] atLimit = Arrays.copyOf(bytes, 16 * 1024 * 1024);
        Arrays.fill(atLimit, bytes.length, atLimit.length, (byte) ' ');
        assert client.run(atLimit).equals(expected);
        String overLimit = client.run(atLimit, new byte[] {' '});
        assert overLimit.contains("bigip.protocol.too-large") : overLimit;

        Thread.currentThread().interrupt();
        try {
            client.invoke(REQUEST);
            throw new AssertionError("pre-interrupted request entered the native library");
        } catch (InterruptedException stopped) {
            assert !Thread.currentThread().isInterrupted();
        }

        System.out.println("native client: ok");
    }
}

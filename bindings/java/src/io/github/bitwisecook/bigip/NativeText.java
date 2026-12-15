// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.nio.charset.StandardCharsets;
import java.util.Objects;

final class NativeText {
    private NativeText() {}

    static byte[] encode(String text, String argument) {
        Objects.requireNonNull(text, argument);
        if (text.indexOf(0) >= 0 || !StandardCharsets.UTF_8.newEncoder().canEncode(text)) {
            throw new IllegalArgumentException("Invalid UTF-8 " + argument);
        }
        return text.getBytes(StandardCharsets.UTF_8);
    }

    static String decode(byte[] bytes) {
        return new String(bytes, StandardCharsets.UTF_8);
    }
}

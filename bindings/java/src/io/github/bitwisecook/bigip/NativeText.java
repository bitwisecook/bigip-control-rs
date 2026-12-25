// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.Objects;

/** Changes text to and from the UTF-8 bytes of the native library. Only the packages of this binding use it. */
public final class NativeText {
    private NativeText() {}

    /**
     * Returns the UTF-8 bytes of a text that has no NUL character.
     *
     * @param text text to encode
     * @param argument name of the text in an error
     * @return the UTF-8 bytes
     * @throws IllegalArgumentException if the text is not valid
     */
    public static byte[] encode(String text, String argument) {
        Objects.requireNonNull(text, argument);
        if (text.indexOf(0) >= 0 || !StandardCharsets.UTF_8.newEncoder().canEncode(text)) {
            throw new IllegalArgumentException("Invalid UTF-8 " + argument);
        }
        return text.getBytes(StandardCharsets.UTF_8);
    }

    /**
     * Returns the text of UTF-8 bytes.
     *
     * @param bytes UTF-8 bytes
     * @return the text
     */
    public static String decode(byte[] bytes) {
        return new String(bytes, StandardCharsets.UTF_8);
    }

    /**
     * Returns an age in milliseconds. A part of a millisecond counts as one, so that only zero is zero.
     *
     * @param age age
     * @return milliseconds
     * @throws IllegalArgumentException if the age is negative
     */
    public static long milliseconds(Duration age) {
        if (age.isNegative()) throw new IllegalArgumentException("The age must not be negative");
        try {
            return age.plusNanos(999_999).toMillis();
        } catch (ArithmeticException tooLong) {
            return Long.MAX_VALUE;
        }
    }
}

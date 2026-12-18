// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.NativeText;

/** HTTP response of a device. It stays valid after the session closes. */
public final class RestResponse {
    private final int status;
    private final List<Header> headers;
    private final byte[] body;

    /** The response that {@link FixtureDevice#answer} gives: the fixture already answered. */
    static final RestResponse ANSWERED = new RestResponse(0, new byte[0][], new byte[0]);

    /** One HTTP header. */
    public static final class Header {
        private final String name;
        private final byte[] value;

        private Header(String name, byte[] value) {
            this.name = name;
            this.value = value;
        }

        /** {@return the header name} */
        public String name() { return name; }

        /** {@return a copy of the original bytes of the value} */
        public byte[] value() { return value.clone(); }

        /** {@return the value as ISO 8859-1 text, with one character for each byte} */
        public String text() { return new String(value, StandardCharsets.ISO_8859_1); }
    }

    /**
     * Makes the response that a {@link RestDriver} returns. The parts fit an
     * {@code HttpResponse<byte[]>} of the JDK. This ignores a header whose name starts with a colon,
     * because it is the status of HTTP/2.
     * @param status HTTP status, from 100 to 999
     * @param headers values of each header, as ISO 8859-1 text
     * @param body original bytes of the body
     * @return the response
     * @throws IllegalArgumentException if a value has a character that is not in ISO 8859-1
     */
    public static RestResponse of(int status, Map<String, List<String>> headers, byte[] body) {
        var entries = new ArrayList<byte[]>();
        headers.forEach((name, values) -> {
            if (name.startsWith(":")) return;
            for (var value : values) {
                if (!StandardCharsets.ISO_8859_1.newEncoder().canEncode(value)) {
                    throw new IllegalArgumentException("The value of a header is not ISO 8859-1 text");
                }
                entries.add(NativeText.encode(name, "header"));
                entries.add(value.getBytes(StandardCharsets.ISO_8859_1));
            }
        });
        return new RestResponse(status, entries.toArray(byte[][]::new), body.clone());
    }

    /**
     * Takes a response of the native library, with the name and the value of each header.
     * The response keeps the body. Only the packages of this binding use it.
     *
     * @param status HTTP status
     * @param headerEntries name and value of each header, in turn
     * @param body bytes of the body
     */
    public RestResponse(int status, byte[][] headerEntries, byte[] body) {
        this.status = status;
        var list = new ArrayList<Header>(headerEntries.length / 2);
        for (int i = 0; i < headerEntries.length; i += 2) {
            list.add(new Header(NativeText.decode(headerEntries[i]), headerEntries[i + 1]));
        }
        this.headers = List.copyOf(list);
        this.body = body;
    }

    /** {@return the HTTP status, which can be an error status} */
    public int status() { return status; }

    /** {@return the headers, where a name can occur more than once} */
    public List<Header> headers() { return headers; }

    /** {@return a copy of the original bytes of the body} */
    public byte[] body() { return body.clone(); }
}

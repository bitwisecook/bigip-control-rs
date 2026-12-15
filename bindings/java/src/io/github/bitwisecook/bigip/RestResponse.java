// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/** HTTP response with owned, read-only status, headers and body bytes. */
public final class RestResponse {
    private final int status;
    private final List<Header> headers;
    private final byte[] body;

    /** An individual HTTP header entry. */
    public static final class Header {
        private final String name;
        private final byte[] value;

        private Header(String name, byte[] value) {
            this.name = name;
            this.value = value;
        }

        /** {@return the header name} */
        public String name() { return name; }

        /** {@return a copy of the exact header value bytes} */
        public byte[] value() { return value.clone(); }

        /** {@return the header value decoded one byte per character} */
        public String text() { return new String(value, StandardCharsets.ISO_8859_1); }
    }

    RestResponse(int status, byte[][] headerEntries, byte[] body) {
        this.status = status;
        var list = new ArrayList<Header>(headerEntries.length / 2);
        for (int i = 0; i < headerEntries.length; i += 2) {
            list.add(new Header(NativeText.decode(headerEntries[i]), headerEntries[i + 1]));
        }
        this.headers = List.copyOf(list);
        this.body = body;
    }

    /** {@return the native HTTP status code} */
    public int status() { return status; }

    /** {@return an immutable list retaining repeated header entries} */
    public List<Header> headers() { return headers; }

    /** {@return a copy of the exact response body bytes} */
    public byte[] body() { return body.clone(); }
}

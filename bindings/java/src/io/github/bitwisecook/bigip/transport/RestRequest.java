// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import static java.nio.charset.StandardCharsets.ISO_8859_1;

import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.NativeText;

/** Request that a {@link RestDriver} sends. */
public final class RestRequest {
    private final String method;
    private final String target;
    private final Map<String, List<String>> headers;
    private final byte[] body;

    /** Takes the method, the target, the body, and the name and the value of each header. */
    RestRequest(byte[][] parts) {
        method = NativeText.decode(parts[0]);
        target = NativeText.decode(parts[1]);
        body = parts[2];
        var entries = new LinkedHashMap<String, List<String>>();
        for (int i = 3; i < parts.length; i += 2) {
            entries.computeIfAbsent(NativeText.decode(parts[i]), name -> new ArrayList<>())
                .add(new String(parts[i + 1], ISO_8859_1));
        }
        entries.replaceAll((name, values) -> List.copyOf(values));
        headers = Collections.unmodifiableMap(entries);
    }

    /** {@return the HTTP method, such as {@code GET}} */
    public String method() { return method; }

    /** {@return the path and the query, without the host} */
    public String target() { return target; }

    /** {@return the values of each header, which have no credentials} */
    public Map<String, List<String>> headers() { return headers; }

    /**
     * Returns the body, which is empty for a read. It can contain the value of a secret, so do not
     * write it to a log. The library overwrites this array when the driver returns.
     * @return the body itself, and not a copy
     */
    public byte[] body() { return body; }

    /** Returns the method and the target, but not the body. */
    @Override
    public String toString() { return "RestRequest[" + method + ' ' + target + ']'; }
}

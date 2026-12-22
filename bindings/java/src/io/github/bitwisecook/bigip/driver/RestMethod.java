// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

/** HTTP method of {@link RestDriver#inspect}. Only the methods that read are available. */
public enum RestMethod {
    /** Reads the headers and the body. */ GET,
    /** Reads only the headers. */ HEAD,
    /** Reads the methods that the route supports. */ OPTIONS;

    int code() { return ordinal() + 1; }
}

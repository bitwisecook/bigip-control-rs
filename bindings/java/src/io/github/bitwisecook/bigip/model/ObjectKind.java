// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

/**
 * Kind of an object in an estate.
 *
 * @deprecated A kind is text in catalogue form, such as {@code "ltm/pool"}. This type goes in the
 *     next minor version.
 */
@Deprecated(forRemoval = true)
public enum ObjectKind {
    /** LTM virtual server. */ VIRTUAL_SERVER("ltm/virtual"),
    /** LTM pool. */ POOL("ltm/pool"),
    /** LTM TCP monitor. */ MONITOR("ltm/monitor/tcp"),
    /** iRule. */ RULE("ltm/rule"),
    /** BIG-IP DNS pool of any record type. */ DNS_POOL("gtm/pool/*"),
    /** BIG-IP DNS wide IP of any record type. */ WIDE_IP("gtm/wideip/*");

    private final String text;

    ObjectKind(String text) { this.text = text; }

    /**
     * Returns the kind in catalogue form.
     *
     * @return the kind, such as {@code "ltm/pool"}
     */
    public String text() { return text; }
}

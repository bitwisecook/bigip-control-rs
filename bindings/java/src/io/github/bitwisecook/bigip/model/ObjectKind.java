// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

/** Kind of an object in an estate. */
public enum ObjectKind {
    /** LTM virtual server. */ VIRTUAL_SERVER,
    /** LTM pool. */ POOL,
    /** LTM monitor. */ MONITOR,
    /** iRule. */ RULE,
    /** BIG-IP DNS pool. */ DNS_POOL,
    /** BIG-IP DNS wide IP. */ WIDE_IP,
    /** Server virtual of BIG-IP DNS. */ DNS_SERVER_VIRTUAL,
    /** LTM profile. */ PROFILE,
    /** Firewall policy. */ FIREWALL_POLICY,
    /** Advanced WAF policy. */ WAF_POLICY;

    private static final ObjectKind[] BY_CODE = values();

    static ObjectKind fromNative(int code) {
        if (code < 1 || code > BY_CODE.length) throw new IllegalStateException("Unknown native object kind");
        return BY_CODE[code - 1];
    }
}

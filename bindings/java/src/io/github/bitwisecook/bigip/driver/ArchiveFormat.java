// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.Locale;

/** The format that an {@link ArchiveDriver} expects. */
public enum ArchiveFormat {
    /** A single configuration file. */
    SCF,
    /** A user configuration set, plain or encrypted. */
    UCS,
    /** A diagnostic snapshot. */
    QKVIEW;

    String nativeName() { return name().toLowerCase(Locale.ROOT); }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

import java.util.Optional;

/**
 * The device examined the change and refused it. Fix the change. {@link #step()} gives the step,
 * and {@link #nativeInfo()} gives the message ID of the device.
 */
public final class RefusedException extends BigipException {
    private static final long serialVersionUID = 1L;

    RefusedException(Details details) { super(details); }

    /** {@return the step that the device refused, if there is one} */
    public Optional<String> step() { return details().step(); }
}

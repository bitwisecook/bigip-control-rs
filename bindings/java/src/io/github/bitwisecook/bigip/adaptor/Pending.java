// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;

/**
 * A value that another resource gives later. Qualify refuses with {@code bigip.preview.pending}
 * until a later edit gives it.
 *
 * @param source the resource that gives it, for people
 */
public record Pending(String source) implements Desired {
    /** Makes sure that the source is not null. */
    public Pending { Objects.requireNonNull(source, "source"); }
}

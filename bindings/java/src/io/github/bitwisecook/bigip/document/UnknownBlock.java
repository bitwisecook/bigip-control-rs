// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

/** A block whose class the types do not have. Its node has the JSON. */
public final class UnknownBlock extends Block {
    UnknownBlock(Node node) { super(node); }
}

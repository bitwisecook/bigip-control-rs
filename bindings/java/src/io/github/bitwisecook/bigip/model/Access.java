// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

/** What a program can do with the objects of a kind. */
public enum Access {
    /** A reviewed kind: read it, and change it through a transaction. */
    MANAGE,
    /** A kind with captured fields: read it only. */
    READ,
    /** A kind with no fields: a link can name it. */
    REFER
}
